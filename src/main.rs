use clap::{Args, Parser, Subcommand};
use std::{ffi::OsString, io::Write, path::{Path, PathBuf}, process::ExitCode};
use glasspack::{add, holes, backend::Backend, change, compare, config, format::{Entry, Kind}, grep, out::Obj, pack, query, query::table::Table, screen, plan::{self, show, Limits}, progress, read::{Archive, ANOTHER}, scan::Scan, util::*, replace, walk, input, os, names::{self, from_top, patterns, Tops}};

#[global_allocator] static MEMORY: glasspack::mem::Alloc = glasspack::mem::Alloc;

#[derive(Parser)]
#[command(name = "glass", version, about = "Small archives of text-like files (logs, CSV, JSON, text) that stay easy to read", after_help = "A file in an archive: A.glass FILE, or A.glass:FILE. Several, and patterns such as '*.log', may follow; an archive with one file needs no name.\nA name wins over a pattern: t.csv is the file at the top if there is one, '**/t.csv' every file of that name; a folder stands for all that is in it.\nExit codes: 0 done; 1 pack, add: some files were skipped, changed while reading, or not deleted, unpack: some files are damaged and were not restored, grep: no match, query: no row, slice and cat --lines: no such line, verify with a folder: they differ; 2 failed.\nSettings: ~/.config/glasspack/config.toml may hold threads = 8, memory = \"2G\", backend = \"small\" (or \"zstd:3\", which is --fast), and the commands allowed as backends:\n  [commands]\n  \"brotli -q 9\" = \"brotli -d\"\nAn example of each command: glass --examples. All commands with their options on one page: glass help --all. For AI agents, one page: glass help agents\nPython, if glasspack was installed with pip: import glasspack; help(glasspack)")]
#[command(disable_help_subcommand = true)]
struct Cli {
    /// JSON Lines: one record per line; notes and errors, also as JSON, on stderr
    #[arg(long, global = true)] json: bool,
    /// For the Python module: cat, head, tail and slice refuse a folder
    #[arg(long, global = true, hide = true)] one: bool,
    #[command(subcommand)] cmd: Cmd,
}

#[derive(Args)]
struct LimitArgs {
    /// Most worker threads at once [default: all cores, but at most 16, unless the backend is slow]
    #[arg(long, short = 'j', value_name = "N", allow_negative_numbers = true, value_parser = threads)] threads: Option<usize>,
    /// Most memory glasspack may use, e.g. 500M or 2G [default: a quarter of RAM]
    #[arg(long, value_name = "SIZE", value_parser = plan::parse_size)] memory: Option<usize>,
}
#[derive(Args)]
struct ProgressArg {
    /// How far it is, on stderr, from the third second on: a bar, or a line every few seconds [default: bar in a terminal, else lines; with --json: off]
    #[arg(long, value_name = "bar|lines|off", value_parser = ["bar", "lines", "off"], hide_possible_values = true)] progress: Option<String>,
}
impl ProgressArg { fn get(&self, json: bool) -> Result<Option<progress::Mode>> { use progress::Mode::*; Ok(match (self.progress.as_deref(), json) {
    (Some("off"), _) | (None, true) => None, (Some("lines"), true) => Some(Json), (Some("lines"), _) => Some(Lines),
    (Some(_), true) => return Err(Error::new("usage", "--json and --progress bar ask for different things").fix("use --progress lines, which are records then")), (Some(_), _) => Some(Bar),
    _ => Some(if std::io::IsTerminal::is_terminal(&std::io::stderr()) && std::env::var_os("TERM").is_none_or(|t| t != "dumb") { Bar } else { Lines }) }) } }
/// How small, and how fast: at most one of these.
#[derive(Args)]
struct LevelArgs {
    /// Packs in about two thirds of the time; the archive is about a tenth larger, and reading is as fast
    #[arg(long, conflicts_with_all = ["small", "backend"])] fast: bool,
    /// Smallest archive, about a fifth smaller: packing takes 10 to 15 times as long, and reading is slower too (about 0.1 seconds for one small file, 10 times as long for a search)
    #[arg(long, conflicts_with = "backend")] small: bool,
    /// Compressor, for those who want to choose it: zstd:1 to zstd:19, xz:0 to xz:6, small, lz4, store, or 'cmd:PROGRAM OPTIONS'; --fast is zstd:3, --small is small [default: pack: zstd:9; add: the one that most of the archive has]
    #[arg(long)] backend: Option<String>,
}
/// `--fast`; `--small` is a backend of its own.
const FAST: &str = "zstd:3";
impl LevelArgs { fn get(&self) -> Option<&str> { if self.fast { Some(FAST) } else if self.small { Some("small") } else { self.backend.as_deref() } } }
#[derive(Args)]
struct MemoryArg {
    /// Most memory glasspack may use, e.g. 500M or 2G [default: a quarter of RAM]
    #[arg(long, value_name = "SIZE", value_parser = plan::parse_size)] memory: Option<usize>,
}
impl MemoryArg { fn get(&self) -> Result<usize> { Ok(LimitArgs { threads: None, memory: self.memory }.get()?.memory) } }
impl LimitArgs { fn get(&self) -> Result<Limits> { let c = config::get()?; Ok(Limits { held: plan::Held::Bytes(0), free: self.threads.or(c.threads).is_none(), threads: self.threads.or(c.threads).unwrap_or_else(plan::default_threads).max(1), memory: self.memory.or(c.memory).unwrap_or_else(plan::default_memory) }) } }

const QUERY_HELP: &str = "Conditions: = != < <= > >= ~ (regular expression) !~ in (a, b) like 'a%' contains x, between 1 and 9, is null, is not null; and, or, not, ( )
Columns: names from the CSV header; in JSON a.b and list[0].b; and for every row _file, _line and _text (the whole line). At most 64 different ones; without --select every column comes.
Numbers compare as numbers; = with a quoted value compares text, upper and lower case differ. A missing or null value, and an empty field of a CSV, matches only 'is null' and = '', so != leaves it out too; \"\" is a text without characters.
--parse prints the parts that have a name; --select _text the whole line. {name} is one word; between quotes or brackets it is all that stands there: '[{time}] \"{request}\" {status}'. For the rest of a line: '(?P<level>\\S+) (?P<message>.*)'.
--sort puts numbers first, then text, then rows without a value; --count-by sorts by 'count desc' unless --sort names one of its columns.
--avg, --std and --percentile leave out what is no number, and a note says how many rows that were; their columns are called avg_ms, std_ms, P99.9_ms, and --sort takes these names too. P50 of 1 and 2 is 1.5, as in NumPy.
Every row is printed; -m N stops after N of them. In a terminal they are a table that fits the window: what is cut or left out is told, and calculated numbers have about 4 digits.
In a pipe or a file whole rows come as they stand there, a CSV with its header; chosen columns and the parts of --parse as CSV with commas.
--format jsonl (or --json) for programs, --format table for a table in a pipe, with everything in it. --format csv: one table with commas, also from files with ; or tabs; files with different columns need --select then.
Exit code 1 if no row is found, as grep.
--sort, --count-by and --percentile keep their rows in memory, up to a quarter of --memory; with -m N --sort needs room only for those.

  glass query logs.glass '*.csv' --where 'status >= 500 and path ~ \"^/api\"' --select path,ms
  glass query logs.glass '*.log' --parse 'took {ms} ms on {host}' --where 'ms > 100' --select _file,_line,ms
  glass query logs.glass '*.csv' --count-by host                                        rows for each host
  glass query logs.glass '*.csv' --avg ms --std ms --percentile 'ms P50 P99' --count-by host
  glass query logs.glass '*.csv' --select ms,path --sort 'ms desc' -m 10                the 10 largest ms";

const VERIFY_HELP: &str = "With a folder every file is compared byte for byte, and what differs is listed:
  changed: NAME             other content, or a folder on one side and a file on the other
  not in the archive: NAME  only the folder has it: glass add ARCHIVE FOLDER/. packs it
  not in the folder: NAME   only the archive has it: glass unpack ARCHIVE /NAME -o FOLDER brings it back
  cannot read: NAME         in the folder, so it was not compared
Exit code 0 if both hold the same, 1 if not, 2 if the archive is damaged. Another time or other permissions are only counted.

Of several archives each one gets a line, and one that is not good does not stop the others: then the exit code is 2, and the last line names the first three, and says how many more there are.
A folder alone stands for all files in it, and in its folders, whose name ends in .glass; links to folders are not followed, but named.

  glass verify logs.glass logs
  glass verify monday.glass tuesday.glass
  glass verify backup                               all archives in this folder";

const PACK_HELP: &str = "One folder is the archive: FOLDER.glass holds what is in it. One file gives FILE.glass, and 'glass unpack FILE.glass' gives it back.
Several need -o; each goes in under its last name, and FOLDER/. stands for what is in a folder.
--exclude takes names in the archive, or patterns: '*.tmp' fits in every folder, '/*.tmp' only at the top, web/cache is a folder with all that is in it, 'tmp/' fits only folders.
A name wins over a pattern: tmp is the one at the top if there is one, '**/tmp' every one. The output says how many files were left out; --delete-originals does not touch them.
To protect an archive against damage, pack first, then protect the archive. To get the files back, repair the archive first, then unpack.
The standard input is first copied to a nameless file on the disk of the archive. If the program before the | fails, what it wrote until then is packed; with 'set -o pipefail' the shell tells you.

  glass pack logs                                   logs.glass
  glass pack app.log                                app.log.glass
  glass pack app.log conf /var/log/syslog -o a.glass  app.log, conf/..., syslog
  glass pack logs --small                           the smallest archive, for what is kept long and read seldom
  glass pack site --exclude '*.tmp' --exclude web/cache
  journalctl | glass pack - --name journal.log -o journal.glass";

const GREP_HELP: &str = "Every match is printed, and lines are whole. -m N stops after N matches of all files together: in GNU grep it counts for each file.

  glass grep 'time(d )?out' logs.glass
  glass grep -i error logs.glass '*.log' -m 20      the first 20
  glass grep error logs.glass:web/app.log -C 2      one file, with two lines around each match
  glass grep -h error logs.glass                    LINE:TEXT, without the names of the files";

const WC_HELP: &str = "The numbers are those of GNU wc with UTF-8: lines are line ends, and a word stands between white space, of any language, and has at least one visible character.
Bytes that are not UTF-8 are no characters. Only characters that Unicode has not given out yet are counted differently: here they are visible.

  glass wc logs.glass              every file, and the total
  glass wc --fast logs.glass       lines and bytes only, at once
  glass wc -l logs.glass web       only the lines, of each file in the folder web";

const ADD_HELP: &str = "A path goes in under its last name: 'glass add logs.glass /var/new/app.log' adds app.log, and a folder keeps its name.

  glass add logs.glass logs/.                      what is new in the folder that logs.glass was made from
  glass add logs.glass today.log --at 2026/12      adds 2026/12/today.log
  glass add logs.glass logs/. --force              also brings files up to date that changed or grew
  glass add logs.glass logs/. --delete-originals   deletes the originals afterwards
  glass add logs.glass logs/. --exclude '*.tmp'    leaves out what glass help pack explains
  dmesg | glass add logs.glass - --name dmesg.txt  what a program writes";

const RM_HELP: &str = "The files go off the list at once; their bytes stay in the archive until 'glass compact'.
A plain name is that of one file, or of a folder with everything in it. A pattern without a slash fits names in every folder: '*.log' also takes web/app.log; '/*.log' only those at the top.
A name wins over a pattern. If one of the names or patterns fits nothing, nothing at all is removed.
It does not look whether a file is damaged. If glass verify says so, first save its good lines: glass unpack logs.glass --partial. After glass rm that is no longer possible.

  glass rm logs.glass app.log web             one file, and a folder
  glass rm logs.glass '*.tmp' --dry-run       shows what would go
  glass rm logs.glass:web/app.log";

const UNPACK_HELP: &str = "Permissions and times come back, but not the special bits setuid, setgid and sticky.";
const COMPACT_HELP: &str = "After glass rm, glass add --force, or many small adds. Blocks that are used as a whole are copied as they are; what is left of others, and small blocks, are packed again.
The new archive is written beside the old one and takes its place when it is complete and checked, with the same permissions. It needs that much disk meanwhile. Whoever reads the old one goes on undisturbed.
It also repairs a damaged list of files, if all else is good; on a disk that fails, write to another one with -o. A damaged file, or what is left of one after glass rm, stops it, and nothing is changed: glass unpack --partial saves the good lines, before glass rm.

  glass compact logs.glass
  glass compact logs.glass -o small.glass       leaves logs.glass as it is
  glass compact logs.glass --drop-unfinished  gives up the end that an interrupted add left";

const MERGE_HELP: &str = "The packed blocks are copied, so it is fast, also between archives with different compressors. The inputs are not touched.
A name that is in two archives with the same content is no conflict; one with different content is an error, before anything is written, unless --on-conflict says which to take.

  glass merge mon.glass tue.glass -o week.glass
  glass merge a.glass b.glass -o all.glass --prefix a --prefix b       a/..., b/...
  glass merge old.glass new.glass -o all.glass --on-conflict keep-last";

#[derive(Args)]
struct Page {
    /// Stop after N results, counted over all files together (GNU grep counts for each file) [default: every result]
    #[arg(long, short = 'm', value_name = "N", value_parser = clap::value_parser!(u64).range(1..))] limit: Option<u64>,
    /// Leave out the first N results
    #[arg(long, value_name = "N", default_value_t = 0)] skip: u64,
    // what everybody gets now; older scripts still ask for it
    #[arg(long = "all", hide = true)] _all: bool,
}
/// How many lines: `10`, or `-10`: all but the last ten; and for `tail` `+10`: from line ten on.
#[derive(Clone, Copy, Debug)]
enum Count { Lines(u64), But(u64), From(u64) }
fn head_count(s: &str) -> std::result::Result<Count, String> { let bad = |_| "use a number of lines such as 10, or -10 for all but the last ten".to_string(); match s.strip_prefix('-') { Some(n) => digits(n).map_err(bad).map(Count::But), None => digits(s.strip_prefix('+').unwrap_or(s)).map_err(bad).map(Count::Lines) } }
fn tail_count(s: &str) -> std::result::Result<Count, String> { let bad = |_| "use a number of lines such as 10, or +10 for everything from line ten on".to_string(); match s.strip_prefix('+') { Some(n) => digits(n).map_err(bad).map(Count::From), None => digits(s.strip_prefix('-').unwrap_or(s)).map_err(bad).map(Count::Lines) } }
/// A number too large to count to stands for the largest.
fn digits(s: &str) -> std::result::Result<u64, ()> { if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) { Err(()) } else { Ok(s.parse().unwrap_or(u64::MAX)) } }

#[derive(Subcommand)]
enum Cmd {
    /// Pack a folder, files, or the standard input into one .glass file; the originals are not touched unless you say --delete-originals
    #[command(after_help = PACK_HELP)]
    Pack {
        /// A folder or a file, several of them, or - for the standard input
        #[arg(required = true, value_name = "INPUT")] inputs: Vec<PathBuf>,
        /// Archive to write [default: for one folder or file its name with .glass, beside it]
        #[arg(long, short)] output: Option<PathBuf>,
        /// What the standard input is called in the archive, e.g. app.log or logs/app.log [default: stdin]
        #[arg(long, value_name = "NAME")] name: Option<std::ffi::OsString>,
        /// Leave out files or folders by their name in the archive, or a pattern like '*.tmp'; may be given several times
        #[arg(long, value_name = "PATTERN", allow_hyphen_values = true)] exclude: Vec<std::ffi::OsString>,
        #[command(flatten)] level: LevelArgs,
        /// Overwrite an existing archive, or an empty file; never anything else
        #[arg(long, short)] force: bool,
        /// Delete the originals afterwards, once every file has been compared with the archive; what the archive cannot bring back as it was, such as another owner or group, is kept. End programs that still write to them first: not every system tells that a file is in use
        #[arg(long, conflicts_with = "force")] delete_originals: bool,
        /// Read the new archive back from the disk and compare every file with its original; only then it gets its name. --delete-originals compares too, right before it deletes
        #[arg(long)] verify: bool,
        #[command(flatten)] progress: ProgressArg,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Add files or folders to an archive; files that are already there unchanged are skipped
    #[command(after_help = ADD_HELP, visible_alias = "append")]
    Add {
        archive: PathBuf,
        /// Files, folders, FOLDER/. for what is in a folder, or - for the standard input
        #[arg(required = true)] paths: Vec<PathBuf>,
        /// Put them into this folder of the archive [default: the top]
        #[arg(long, value_name = "FOLDER")] at: Option<std::ffi::OsString>,
        /// What the standard input is called in the archive [default: stdin]
        #[arg(long, value_name = "NAME")] name: Option<std::ffi::OsString>,
        /// Leave out files or folders by their name in the archive, or a pattern like '*.tmp'; may be given several times
        #[arg(long, value_name = "PATTERN", allow_hyphen_values = true)] exclude: Vec<std::ffi::OsString>,
        #[command(flatten)] level: LevelArgs,
        /// Bring changed files up to date: they take the place of their older version in the archive, and nothing else is replaced
        #[arg(long, short)] force: bool,
        /// Delete the originals afterwards, once every one has been compared with the archive; what the archive cannot bring back as it was, such as another owner or group, is kept. End programs that still write to them first: not every system tells that a file is in use
        #[arg(long)] delete_originals: bool,
        /// Give up what an interrupted add or rm left unfinished at the end of the archive
        #[arg(long)] drop_unfinished: bool,
        #[command(flatten)] progress: ProgressArg,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Take files off an archive's list; 'glass compact' then gives their space back
    #[command(after_help = RM_HELP, visible_alias = "remove")]
    Rm {
        archive: PathBuf,
        /// Names of files or folders, or patterns like '*.log' or 'logs/**'
        paths: Vec<std::ffi::OsString>,
        /// Only list what would be removed
        #[arg(long, short = 'n')] dry_run: bool,
        /// Give up what an interrupted add or rm left unfinished at the end of the archive
        #[arg(long)] drop_unfinished: bool,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Give back the space of files that were removed or replaced, and join the small blocks of many adds
    #[command(after_help = COMPACT_HELP)]
    Compact {
        archive: PathBuf,
        /// Write the new archive here and leave the old one alone [default: it takes the place of the old one]
        #[arg(long, short)] output: Option<PathBuf>,
        /// Give up what an interrupted add or rm left unfinished at the end of the archive, and nothing else; it says which files were in it
        #[arg(long)] drop_unfinished: bool,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Join archives into a new one, without packing anything again
    #[command(after_help = MERGE_HELP)]
    Merge {
        #[arg(required = true, value_name = "ARCHIVE")] archives: Vec<PathBuf>,
        /// Archive to write
        #[arg(long, short, required = true)] output: PathBuf,
        /// A name that several archives have, with different content
        #[arg(long, value_name = "error|keep-first|keep-last", value_parser = ["error", "keep-first", "keep-last"], default_value = "error", hide_possible_values = true, hide_default_value = true)] on_conflict: String,
        /// Put what is in an archive into this folder; once for each archive, in their order, '' for the top
        #[arg(long, value_name = "FOLDER")] prefix: Vec<std::ffi::OsString>,
        /// Overwrite an existing archive, or an empty file; never anything else
        #[arg(long, short)] force: bool,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Restore the folder, or only the files that match
    #[command(after_help = UNPACK_HELP)]
    #[command(alias = "extract", alias = "x")]
    Unpack {
        archive: PathBuf,
        /// Only these files, e.g. '*.csv' or 'logs/**'
        globs: Vec<std::ffi::OsString>,
        /// Folder to create, or one that is there: no file in it is ever overwritten [default: a new folder with the archive's name without .glass, in the current folder; from NAME.glass with only the file NAME in it, that file]
        #[arg(long, short, short_aliases = ['C', 'd'])] output: Option<PathBuf>,
        /// Of files that are damaged write the good parts, as NAME.partial: whole lines of text, and zeros in place of what is lost in others
        #[arg(long)] partial: bool,
        #[command(flatten)] progress: ProgressArg,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Print files from the archive, byte for byte; made for pipes
    Cat {
        archive: PathBuf,
        /// Names of files or folders, or patterns like '*.log'; an archive with one file needs none
        paths: Vec<std::ffi::OsString>,
        /// Only these lines: 100:200, 100:, :50, or -20 for the last 20
        #[arg(short = 'L', long, value_name = "FROM:TO", allow_hyphen_values = true)] lines: Option<String>,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Print the first lines of files, byte for byte; of several, each under a line ==> NAME <==
    Head {
        archive: PathBuf,
        /// Names of files or folders, or patterns like '*.log'; an archive with one file needs none
        paths: Vec<std::ffi::OsString>,
        /// So many lines, -5 for short; -n -N: all but the last N
        #[arg(short = 'n', long = "lines", value_name = "N", default_value = "10", allow_hyphen_values = true, value_parser = head_count)] n: Count,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Print the last lines of files, byte for byte; of several, each under a line ==> NAME <==
    Tail {
        archive: PathBuf,
        /// Names of files or folders, or patterns like '*.log'; an archive with one file needs none
        paths: Vec<std::ffi::OsString>,
        /// So many lines, -5 for short; -n +N: from line N on
        #[arg(short = 'n', long = "lines", value_name = "N", default_value = "10", allow_hyphen_values = true, value_parser = tail_count)] n: Count,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Print a range of lines of files, byte for byte; of several, each under a line ==> NAME <==
    Slice {
        archive: PathBuf,
        /// Names of files or folders, or patterns like '*.log'; an archive with one file needs none
        paths: Vec<std::ffi::OsString>,
        /// 100:200 (both included), 100:, :50, 7, or -20 for the last 20
        #[arg(short = 'L', long, value_name = "FROM:TO", allow_hyphen_values = true)] lines: String,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Count lines, words and bytes; of several files also the total, and without a name of every file
    #[command(after_help = WC_HELP)]
    Wc {
        archive: PathBuf,
        /// Names of files or folders, or patterns like '*.log' [default: every file]
        paths: Vec<std::ffi::OsString>,
        /// Only lines and bytes, from the index: nothing is unpacked
        #[arg(long)] fast: bool,
        /// Only the number of lines, as wc -l prints it; from the index too
        #[arg(short, long)] lines: bool,
        #[command(flatten)] limits: LimitArgs,
    },
    /// List the archive
    #[command(alias = "list")]
    Ls {
        archive: PathBuf,
        /// Only these files, e.g. '*.csv' or 'logs/**'
        globs: Vec<std::ffi::OsString>,
        /// Also show size in bytes, number of lines, and time (UTC), in this order; and folders too
        #[arg(long, short)] long: bool,
        #[command(flatten)] memory: MemoryArg,
    },
    /// Search lines with a regular expression; prints file:line:text of every match (-m N: of the first N)
    #[command(alias = "search", after_help = GREP_HELP, disable_help_flag = true)]
    Grep {
        pattern: String, archive: PathBuf,
        /// Only these files, e.g. '*.csv' or 'logs/**'
        globs: Vec<std::ffi::OsString>,
        #[command(flatten)] page: Page,
        /// Upper and lower case are the same
        #[arg(long, short)] ignore_case: bool,
        /// The pattern is plain text, not an expression
        #[arg(long, short = 'F')] fixed: bool,
        /// Only whole words
        #[arg(long, short)] word: bool,
        /// Lines that do not match
        #[arg(long, short = 'v')] invert: bool,
        /// Only the number of matching lines in each file
        #[arg(long, short, conflicts_with_all = ["files", "context"])] count: bool,
        /// Only the names of files with a match
        #[arg(long, short = 'l', conflicts_with = "context")] files: bool,
        /// Also show N lines before and after each match
        #[arg(long, short = 'C', value_name = "N", default_value_t = 0)] context: u64,
        /// Also show N lines after each match
        #[arg(long, short = 'A', value_name = "N", conflicts_with_all = ["count", "files"])] after_context: Option<u64>,
        /// Also show N lines before each match
        #[arg(long, short = 'B', value_name = "N", conflicts_with_all = ["count", "files"])] before_context: Option<u64>,
        /// Shorten longer lines around the match; at least 40 [default: whole lines]
        #[arg(long, value_name = "BYTES", value_parser = width)] width: Option<usize>,
        /// Leave out the name of the file: LINE:TEXT, and with -c only the number
        #[arg(short = 'h', long = "no-filename", overrides_with = "names")] bare: bool,
        /// Print help
        #[arg(long, action = clap::ArgAction::HelpLong)] help: Option<bool>,
        #[arg(long, hide = true)] plain: bool,
        // what fingers type out of habit; glass grep always does these
        #[arg(short = 'n', long = "line-number", hide = true)] _numbers: bool,
        #[arg(short = 'r', long = "recursive", hide = true)] _folders: bool,
        #[arg(short = 'E', long = "extended-regexp", hide = true)] _extended: bool,
        #[arg(id = "names", short = 'H', long = "with-filename", hide = true, overrides_with = "bare")] _names: bool,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Filter rows of CSV and JSON files (and, with --parse, of any text) and choose columns; prints every row (-m N: the first N)
    #[command(after_help = QUERY_HELP)]
    Query {
        archive: PathBuf,
        /// Only these files, e.g. '*.csv' or 'logs/**'
        globs: Vec<std::ffi::OsString>,
        #[command(flatten)] page: Page,
        /// Rows to keep, e.g. "status >= 500 and host = 'om2'"
        #[arg(long, short, value_name = "CONDITION")] r#where: Option<String>,
        /// Columns to print, e.g. path,ms or 'id,"size, MB"' [default: whole rows]
        #[arg(long, short, value_name = "COLUMNS")] select: Option<String>,
        /// Only the number of rows
        #[arg(long, short, conflicts_with = "select")] count: bool,
        /// Sort by a column: ms, or 'ms desc' for the largest first
        #[arg(long, value_name = "COLUMN", alias = "order-by", allow_hyphen_values = true, conflicts_with = "count")] sort: Option<String>,
        /// How often each value of these columns occurs, the most frequent first
        #[arg(long, value_name = "COLUMNS", alias = "group-by", conflicts_with_all = ["count", "select"])] count_by: Option<String>,
        /// The mean of a column, or of several: ms, or 'ms,size'; with --count-by for each group
        #[arg(long, value_name = "COLUMNS", allow_hyphen_values = true, conflicts_with_all = ["count", "select"])] avg: Option<String>,
        /// The standard deviation (n - 1) of a column, or of several
        #[arg(long, value_name = "COLUMNS", allow_hyphen_values = true, conflicts_with_all = ["count", "select"])] std: Option<String>,
        /// Percentiles of a column, from P0 to P100: 'ms P50 P99 P99.9'; may be given several times
        #[arg(long, value_name = "COLUMN P..", allow_hyphen_values = true, conflicts_with_all = ["count", "select"])] percentile: Vec<String>,
        /// Take lines of text apart and print the parts, e.g. 'took {ms} ms on {host}'; or a regular expression with (?P<name>...)
        #[arg(long, short, value_name = "TEMPLATE")] parse: Option<String>,
        /// Whether CSV files begin with the names of the columns [default: look]; without names they are c1, c2, ...
        #[arg(long, value_name = "yes|no", value_parser = ["yes", "no"])] header: Option<String>,
        /// How rows are printed; --json is jsonl, with notes and errors as JSON too [default: in a terminal a table that fits the window, else csv]
        #[arg(long, value_name = "table|csv|jsonl", value_parser = ["table", "csv", "jsonl"], hide_possible_values = true)] format: Option<String>, // csv if not typed
        #[arg(long, hide = true)] plain: bool,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Show what the files hold: columns with types and examples, or the shapes of text lines
    Schema {
        archive: PathBuf,
        /// Only these files, e.g. '*.csv' or 'logs/**'
        globs: Vec<std::ffi::OsString>,
        /// Whether CSV files begin with the names of the columns [default: look]
        #[arg(long, value_name = "yes|no", value_parser = ["yes", "no"])] header: Option<String>,
        /// Every group of files and every shape [default: the 10 most frequent]; of each group at most 300 columns
        #[arg(long)] all: bool,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Show sizes: what each kind of file takes, before and after
    Info { archive: PathBuf, #[command(flatten)] memory: MemoryArg },
    /// Read everything and check every checksum, of one archive or many; with the folder that was packed, also compare every file in it with the archive
    #[command(after_help = VERIFY_HELP, override_usage = "glass verify [OPTIONS] <ARCHIVE> [FOLDER]\n       glass verify [OPTIONS] <ARCHIVE>...\n       glass verify [OPTIONS] <FOLDER WITH ARCHIVES>...")]
    Verify {
        /// An archive, and the folder that was packed if you want to know whether it still holds the same; or several archives; or folders: all archives in them
        #[arg(required = true, value_name = "ARCHIVE")] archives: Vec<PathBuf>,
        #[command(flatten)] limits: LimitArgs,
    },
    /// Help on all commands or one
    Help { /** The name of a command; or examples, or agents: one page for AI agents */ command: Option<String>, /** Every command with its options, on one page */ #[arg(long)] all: bool },
}

/// Which of these are names of files, links or folders, and not patterns.
fn names(a: &Archive, globs: &[std::ffi::OsString]) -> Vec<bool> {
    let want: Vec<&[u8]> = globs.iter().map(|g| from_top(g)).collect(); let t = Tops::new(want.iter().copied()); let mut there = std::collections::HashSet::new();
    if !t.set.is_empty() { for e in &a.index.entries { t.of(a.index.path(e), &mut |n| { there.insert(n); false }); } }
    want.iter().map(|w| there.contains(w)).collect()
}
/// What was typed, with `/` between folders where another sign stands there and no name in the archive has it.
fn slashes<'a>(a: &Archive, given: &'a [std::ffi::OsString]) -> std::borrow::Cow<'a, [std::ffi::OsString]> {
    if given.iter().all(|g| os::with_slashes(g).is_none()) { return given.into() } let there = names(a, given); given.iter().zip(there).map(|(g, there)| os::with_slashes(g).filter(|_| !there).unwrap_or_else(|| g.clone())).collect()
}
/// Numbers of the text files that match, in archive order; and how many others matched.
fn text_files(a: &Archive, path: &Path, globs: &[std::ffi::OsString]) -> Result<(Vec<u32>, usize)> {
    let globs = &slashes(a, globs)[..]; let m = chosen(a, path, globs)?; let (mut v, mut other) = (vec![], 0);
    for (i, e) in a.index.entries.iter().enumerate().filter(|(_, e)| matches!(e.kind, Kind::File(_)) && m(a.index.path(e))) { if walk::is_text(e.kind) { v.push(i as u32) } else { other += 1 } }
    Ok((v, other))
}
/// The matcher. A name wins over a pattern: `t.csv` is the file at the top if there is one, or the folder with all that is in it, and only then every t.csv.
/// An error if one of them fits nothing, since the answer would silently leave out what it was meant to add.
fn chosen<'g>(a: &Archive, path: &Path, globs: &'g [std::ffi::OsString]) -> Result<impl Fn(&[u8]) -> bool + use<'g>> {
    if globs.iter().any(|g| g.is_empty()) { return Err(Error::new("name", "one of the names is empty").fix("a variable of the shell that is not set gives that; for every file, name none")) }
    let named = names(a, globs); let mut rest = vec![]; // the patterns
    for (g, _) in globs.iter().zip(&named).filter(|x| !x.1) { rest.push(g.to_str().ok_or_else(|| Error::new("no-match", format!("the archive has no {}, and as a pattern it is not UTF-8", g.display())).fix("a pattern can have ? in place of each odd character; glass ls shows the names"))?) }
    let set = patterns(rest.iter().copied())?; let all = globs.is_empty(); let (mut seen, mut hits) = (vec![false; rest.len()], vec![]);
    if !rest.is_empty() { for e in &a.index.entries { set.fitting(a.index.path(e), &mut hits); for h in &hits { seen[h / 2] = true } } }
    if let Some(i) = seen.iter().position(|s| !s) {
        let g = rest[i]; let (like, run) = suggest(a, g, path); let run = run.filter(|_| like.starts_with("did")); let jq = g.trim(); let jq = jq.strip_prefix("select(").and_then(|r| r.strip_suffix(')')).unwrap_or(jq);
        return Err(Error::new("no-match", format!("no file in the archive matches '{g}'")).fix(
            if g.trim_start().to_lowercase().starts_with("select ") { "it takes no SQL; the parts are options: --where 'ms > 100' --select host,ms".into() }
            else if g.contains(['=', '<', '>', '~']) && !g.contains(['/', '*']) && query::expr::parse(jq, &mut Default::default()).is_ok() {
                let mut files = String::new(); for (o, n) in globs.iter().zip(&named) { if *n || o.to_str().is_some_and(|o| rest.iter().zip(&seen).any(|(r, s)| *s && *r == o)) { files += &format!("{} ", shell(Path::new(o))) } } // the others are files
                format!("a condition on rows belongs to --where: glass query {} {files}--where {}", shell(path), shell(Path::new(jq))) }
            else if g.contains(".glass") && Path::new(g).is_file() { "that is another archive, and one is read at a time; glass merge A.glass B.glass -o C.glass makes one of several".into() }
            else if like.starts_with("see") && Path::new(g).exists() { format!("{like}; a pattern like *.log needs quotes, '*.log', or the shell puts in the names of the files here") } else { like }).run(run))
    }
    let whole = Tops::new(globs.iter().zip(&named).filter(|x| *x.1).map(|x| from_top(x.0))); let some = !rest.is_empty();
    Ok(move |p: &[u8]| all || whole.of(p, &mut |_| true) || some && set.fits(p))
}

fn range(msg: String, was: &str, want: &str) -> Error { Error::new("lines", msg).fix(format!("-L {want}")).run(Run::Swap(was.into(), want.into())) }
/// `100:200`, `100:`, `:50`, `7`, `-20:` or `-20`; `total` = lines in the file
fn line_range(s: &str, total: u64) -> Result<(u64, u64)> {
    let bad = || {
        let msg = format!("cannot read the line range '{s}'"); let n = |t: &str| t.parse::<u64>().is_ok_and(|n| n > 0);
        // 1-3, 1,3 and 1..3 are what others write, and 98:end or 98:$
        if let Some((a, b)) = ["...", "..", "-", ","].iter().find_map(|p| s.split_once(p)).filter(|(a, b)| n(a) && n(b)) { return range(msg, s, &format!("{a}:{b}")) }
        if let Some((a, _)) = s.split_once([':', '-', ',']).filter(|(a, b)| n(a) && matches!(&b.to_lowercase()[..], "end" | "$" | "last" | "eof" | "")) { let want = format!("{a}:"); return Error::new("lines", msg).fix(format!("to the last line: -L {want}")).run(Run::Swap(s.into(), want.into())) }
        Error::new("lines", msg).fix("use 100:200, 100:, :50, or -20 for the last 20 lines") }; if s.is_empty() { return Err(bad()) }
    let (a, b) = match s.split_once(':') { Some(x) => x, None if s.starts_with('-') => (s, ""), None => (s, s) }; // -5: the last five, as in tail
    let num = |t: &str| if t.is_empty() { Ok(None) } else { t.parse::<i64>().map(Some).map_err(|_| bad()) }; let (x, y) = (num(a)?, num(b)?); let back = |t: &str| t.starts_with('-');
    // counted from both ends, which comes first depends on the length of the file: a short one just has no such lines
    if let Some((x, y)) = x.zip(y).filter(|&(x, y)| back(a) == back(b) && x > y && y != 0) {
        if b.starts_with('+') { return Err(range(format!("cannot read the line range '{s}'"), s, &format!("{x}:{}", x.saturating_add(y)))) } // so many lines more
        return Err(range(format!("the line range '{s}' runs backwards: {x} comes after {y}"), s, &format!("{b}:{a}"))) }
    if y == Some(0) && !back(b) && !back(a) { return Err(bad()) }
    let place = |t: &str, x: i64| if back(t) { (total as i64).saturating_add(x + 1).max(0) as u64 } else { x as u64 };
    Ok((x.map_or(1, |x| place(a, x).max(1)), y.filter(|&y| y != 0 || back(b)).map_or(u64::MAX, |y| place(b, y)))) // -100:0 is what others write for the last 100
}
/// What to say if files do not have the lines `s` that were asked for; and whether none of them has any. The first or last N of a short file are all of it, as in `head` and `tail`.
fn beyond(a: &Archive, archive: &Path, want: &[walk::Want], s: &str) -> (Option<String>, bool) {
    let (x, y) = s.split_once(':').unwrap_or(if s.starts_with('-') { (s, "") } else { (s, s) }); if x.is_empty() || (y.is_empty() || y == "0") && x.starts_with('-') { return (None, false) }
    let entry = |w: &walk::Want| &a.index.entries[w.file as usize]; let has = |w: &walk::Want| a.index.all_lines(entry(w)); let name = |w: &walk::Want| String::from_utf8_lossy(a.index.path(entry(w))).into_owned();
    let none: Vec<_> = want.iter().filter(|w| w.from > w.to.min(has(w))).collect(); let line = if x.starts_with('-') { None } else { Some(x.trim_start_matches('+')) };
    let note = match (want, &none[..]) {
        ([w], []) => (!y.starts_with('-') && !y.is_empty() && w.to > has(w)).then(|| format!("{} ends at line {}", name(w), has(w))),
        ([w], _) => { let (n, f) = (has(w), name(w)); Some(if n == 0 { format!("{f} is empty") } else { format!("{f} has {}, so {}; the last 10: glass slice {} {} -L -10", glasspack::util::count(n, "line"), if let Some(x) = line { format!("there is no line {x}") } else { format!("nothing stands at {s}") }, shell(archive), on_disk(Path::new(&f))) }) }
        (_, []) => None,
        (_, [w, ..]) => { let (k, n, what) = (none.len(), want.len(), line.map_or(format!("lines at {s}"), |x| format!("line {x}"))); Some(if k == n { format!("none of the {n} files has {what}") } else { format!("{k} of {n} files {} no {what}: {}{}", if k == 1 { "has" } else { "have" }, name(w), if k > 1 { ", ..." } else { "" }) }) }
    };
    (note, !want.is_empty() && none.len() == want.len())
}
fn date(t: i64) -> String {
    let (d, s) = (t.div_euclid(86400) + 719468, t.rem_euclid(86400)); // days to year-month-day (UTC)
    let era = d.div_euclid(146097); let doe = d.rem_euclid(146097); let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153; let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{:02}T{:02}:{:02}:{:02}Z", yoe + era * 400 + (m <= 2) as i64, doy - (153 * mp + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60)
}

/// Like `println!`, but output that cannot be written is an error, not a panic.
macro_rules! say { ($($x:tt)*) => { screen::line(&format!($($x)*))? } }

fn run(cli: Cli) -> Result<u8> {
    let started = std::time::Instant::now(); let json = cli.json;
    use screen::Part::{Fact, Next}; let records = |n: &[String]| for x in n { let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("note", x.as_bytes()); j.line(); let _ = std::io::stderr().write_all(&b); };
    let notes = |n: &[String]| if json { records(n) } else { screen::notes(Fact, n) }; let next = |n: &[String]| if json { records(n) } else { screen::notes(Next, n) }; // what there is to know, and what to do
    if !matches!(cli.cmd, Cmd::Help { .. }) { notes(config::note().as_slice()) }
    let record = |f: &dyn Fn(&mut Obj)| -> Result<()> { let mut b = vec![]; let mut j = Obj::new(&mut b); f(&mut j); j.line(); Ok(std::io::stdout().write_all(&b)?) };
    // of little work the speed says nothing
    let speed = |b: u64| { let t = started.elapsed().as_secs_f64(); if t < 0.1 || b < 1_000_000 { format!("{t:.2} s") } else { format!("{t:.2} s, {:.0} MB/s", b as f64 / 1e6 / t) } };
    let stdout = screen::stdout();
    let open = |p: &Path, memory: usize| -> Result<Archive> { let a = Archive::open(p, memory)?; if let Some(n) = a.note() { notes(&[n]) } Ok(a) };
    // for what only looks at the index: that must fit too
    let listing = |p: &Path, memory: usize| -> Result<Archive> { let a = open(p, memory)?; plan::listing(memory, a.index.memory())?; Ok(a) };
    let not_text = |n: usize| if n > 0 { notes(&[if n == 1 { "1 file is not text and was left out".into() } else { format!("{n} files are not text and were left out") }]) };
    let from_memory = || if os::from_memory() { notes(&["the archive could not be read from the disk itself: what was compared came from the memory of the system, so a fault of the disk may not have been seen".into()]) };
    let remove = |archive: &Path, scan: &Scan, folder: Option<&Path>, alone: bool, r: &pack::Report, l: &Limits, mode: Option<progress::Mode>| -> Result<u8> {
        if !r.warnings.is_empty() { notes(&[format!("no original was deleted, because not everything could be packed{}", if r.verified.is_some() { " and compared" } else { "" })]); return Ok(1) }
        let told = os::from_memory(); let r = { let _shown = progress::show(mode); replace::originals(archive, scan, folder, alone, l)? }; if !told { from_memory() } let n = r.kept.len(); notes(&r.kept[..n.min(20)]); if n > 20 { notes(&[format!("and {} more were kept", n - 20)]) }
        if r.owned > 0 { notes(&[format!("{} kept for the owner or group, which the archive does not hold; if that does not matter, delete them yourself", if r.owned == 1 { "1 was".into() } else { format!("{} were", r.owned) })]) }
        if r.links > 0 { notes(&[format!("{} of the deleted files were hard links; they come back as separate copies", r.links)]) }
        if json { record(&|j| { j.num("deleted", r.files as u64).num("deleted_bytes", r.bytes).num("kept", n as u64); })? } else { say!("compared with the archive, then deleted {}, {}", glasspack::util::count(r.files as u64, "file"), show(r.bytes)) }
        if let (Some(f), true) = (folder, scan.left.any()) { notes(&[format!("{} stays, with what --exclude left out", f.display())]) }
        Ok((n > 0) as u8)
    };
    match cli.cmd {
        Cmd::Pack { inputs: given, output, name, exclude, level, force, delete_originals, verify, progress, limits } => {
            let mode = progress.get(json)?; let inputs = stars(given)?;
            glasspack::mem::HUGE_PAGES.store(true, std::sync::atomic::Ordering::Relaxed);
            let stdin = stdin_name(&inputs, name.as_deref(), delete_originals)?; let folder = &inputs[0];
            // one folder is the archive; anything else goes into it under its name
            let whole = inputs.len() == 1 && stdin.is_none() && std::fs::metadata(folder).map_or(true, |m| m.is_dir());
            let dest = if whole {
                let real = os::real(folder).map_err(|e| {
                    let b = bytes(folder); let folder = PathBuf::from(os::word(&b[..b.iter().rposition(|&c| !os::between(c)).map_or(b.len(), |i| i + 1)]));
                    let (left, x) = (replace::leaving(&folder), io_at(&folder)(e)); if !left.exists() { return x }
                    // it may hold the archive itself, or files made since: let `add` compare before anything more is deleted
                    let archive = output.clone().unwrap_or_else(|| { let mut n = folder.as_os_str().to_owned(); n.push(".glass"); n.into() });
                    x.fix(format!("there is a folder {0}. If a --delete-originals that was interrupted while deleting left it, it may hold files that are nowhere else. To finish that, with every file compared first: {1}", shell(&left), os::to_rename(&shell(&left), &shell(&folder), &format!("glass add {} {} --delete-originals{}", shell(&archive), os::all_in(&shell(&folder)), names::typed(&exclude)))))
                })?;
                let own = { let mut b = bytes(folder); while b.len() > 1 { b = match b { [r @ .., c] if os::between(*c) => r, [r @ .., c, b'.'] if os::between(*c) => r, _ => break } } Path::new(os::word(b)) }; // `link/` is the folder it leads to
                if delete_originals && std::fs::symlink_metadata(own).is_ok_and(|m| m.is_symlink()) { return Err(Error::new("link", format!("{} is a link to a folder", folder.display())).fix("with --delete-originals, give the folder itself")) }
                match output { Some(o) => o, None => {
                    let mut n = real.file_name().ok_or_else(|| Error::new("name", "this folder has no name").fix("name the archive with -o"))?.to_owned(); n.push(".glass");
                    // beside the folder as the user wrote it, so that the path printed is one they recognise
                    match folder.file_name() { Some(_) => folder.with_file_name(n), None => real.with_file_name(n) }
                } }
            } else {
                if let ([p], Ok(m)) = (&inputs[..], std::fs::symlink_metadata(folder)) { if m.is_symlink() && std::fs::metadata(p).is_ok_and(|m| m.is_file()) { // an archive with nothing but a link helps nobody
                    let to = os::real(p).map_err(io_at(p))?; let o = output.clone().unwrap_or_else(|| glass_name(p)); return Err(Error::new("link", format!("{} is a link to {}", p.display(), to.display())).fix(format!("give the file itself: glass pack {} -o {}", shell(&to), on_disk(&o)))) } }
                match output { Some(o) => o, None if stdin.is_none() && inputs.len() == 1 => glass_name(folder), None => {
                    let e = Error::new("usage", if inputs.len() == 1 { "what comes from the standard input has no name, so the archive needs one" } else { "an archive of several inputs needs a name" });
                    let list = |v: &mut dyn Iterator<Item = &PathBuf>| v.map(|p| if input::is_stdin(p) { "- --name NAME".into() } else { on_disk(p) }).collect::<Vec<_>>().join(" "); let new = |p: &&PathBuf| bytes(p).ends_with(b".glass") && std::fs::symlink_metadata(p).is_err();
                    return Err(match inputs.iter().find(new) { // `glass pack logs logs.glass`
                        Some(a) if inputs.len() > 1 && inputs.len() < 5 => e.fix(format!("name it with -o: glass pack {} -o {}", list(&mut inputs.iter().filter(|p| !new(p))), on_disk(a))),
                        _ if inputs.len() < 5 => e.fix(format!("name it with -o: glass pack {} -o NAME.glass", list(&mut inputs.iter()))), _ => e.fix("name it with -o NAME.glass") })
                } }
            };
            let gate = pack::Gate::default();
            #[cfg(feature = "experimental")] let gate = std::env::var("GLASS_GATE").ok().and_then(|v| { let (a, b) = v.split_once(',')?; Some(pack::Gate { far: a.parse().ok()?, near: b.parse().ok()? }) }).unwrap_or(gate);
            let backend = Backend::parse(level.get().or(config::get()?.backend.as_deref()).unwrap_or("zstd:9"))?; let l = limits.get()?;
            let o = pack::Options { backend, limits: l, force, gate, deletes: delete_originals, verify, exclude };
            let (r, scan) = { let _shown = progress::show(mode); if whole { pack::pack(folder, &dest, &o)? } else { pack::pack_all(&inputs, stdin.as_deref(), &dest, &o)? } };
            notes(&r.notes); from_memory(); notes(&r.warnings); next(&unread(r.lost));
            if json { record(&|j| { j.str("archive", bytes(&dest)).num("files", r.files as u64).num("bytes", r.bytes).num("packed", r.packed).num("skipped_or_changed", r.warnings.len() as u64); if let Some((n, grown, used)) = r.verified { j.num("verified", n as u64); for (k, n) in [("grown", grown), ("in_use", used)] { if n > 0 { j.num(k, n as u64); } } } left_json(j, &scan); lost_json(j, r.lost); })? }
            else { say!("{}: {}, {} -> {} ({:.2}x) in {}{}", dest.display(), glasspack::util::count(r.files as u64, "file"), show(r.bytes), show(r.packed), r.bytes as f64 / r.packed as f64, speed(r.bytes), left(&scan) + &lost(r.lost)) }
            if let (Some((n, grown, used)), false) = (r.verified, json) { say!("read back{}: {} the same as the original{}{}{}", if os::from_memory() { "" } else { " from the disk" }, if n == 1 { "1 file is".into() } else { format!("{n} files are") }, if n == 1 { "" } else { "s" }, match grown { 0 => String::new(), 1 => "; 1 is longer now than when it was packed".into(), _ => format!("; {grown} are longer now than when they were packed") }, if used > 0 { format!("; {used} more, but another program has {} open to write", if used == 1 { "it" } else { "them" }) } else { String::new() }) }
            if std::env::var_os("GLASS_STATS").is_some() { eprintln!("packed {} index {} repeated {} shaped {} peak {}", r.packed, r.index, r.repeated, r.shaped, os::peak()) }
            if delete_originals { return remove(&dest, &scan, whole.then_some(folder), true, &r, &l, mode) }
            Ok(!r.warnings.is_empty() as u8)
        }
        Cmd::Add { archive, paths, at, name, exclude, level, force, delete_originals, drop_unfinished, progress, limits } => {
            let mode = progress.get(json)?; let paths = stars(paths)?;
            glasspack::mem::HUGE_PAGES.store(true, std::sync::atomic::Ordering::Relaxed);
            let l = limits.get()?; let at = at.map_or(Ok(vec![]), |s| add::folder_name("--at", &s))?; let backend = level.get().map(Backend::parse).transpose()?;
            let stdin = stdin_name(&paths, name.as_deref(), delete_originals)?; let shown = progress::show(mode); let x = add::add(&archive, &paths, &add::Options { limits: l, backend, at, force, gate: pack::Gate::default(), stdin, exclude, deletes: delete_originals, drop: drop_unfinished }); drop(shown); let x = x?; let r = &x.report;
            notes(&r.notes); notes(&r.warnings); next(&unread(r.lost));
            if json { record(&|j| { j.str("archive", bytes(&archive)).num("files", r.files as u64).num("replaced", x.replaced as u64).num("unchanged", x.same as u64).num("bytes", r.bytes).num("packed", r.packed).num("skipped_or_changed", r.warnings.len() as u64); left_json(j, &x.scan); lost_json(j, r.lost); })? }
            else {
                let mut more = String::new(); if x.replaced > 0 { more += &format!(", {} of them in place of an older version", x.replaced) } if x.same > 0 { more += &format!("; {} already there", x.same) }
                say!("{}: added {}{more}; {} -> {} in {}{}", archive.display(), glasspack::util::count(r.files as u64, "file"), show(r.bytes), show(r.packed), speed(r.bytes), left(&x.scan) + &lost(r.lost))
            }
            if std::env::var_os("GLASS_STATS").is_some() { eprintln!("packed {} index {} repeated {} shaped {} peak {}", r.packed, r.index, r.repeated, r.shaped, os::peak()) }
            if delete_originals { return remove(&archive, &x.scan, None, false, r, &l, mode) }
            Ok(!r.warnings.is_empty() as u8)
        }
        Cmd::Rm { archive, paths, dry_run, drop_unfinished, limits } => {
            let (l, (archive, paths)) = (limits.get()?, target(archive, paths)?);
            if paths.is_empty() && drop_unfinished { return Err(Error::new("usage", "nothing is named that should be removed").fix("to give up only the unfinished end of the archive, there is glass compact").run(Run::Words(["compact".into(), archive.into(), "--drop-unfinished".into()].into()))) }
            if paths.is_empty() { return Err(Error::new("usage", "nothing is named that should be removed").fix(format!("name files, folders or patterns: glass rm {} NAME...; glass ls shows the names", shell(&archive)))) }
            let r = change::remove(&archive, &|a| leaving(a, &archive, &paths), dry_run, drop_unfinished, &l)?; notes(&r.notes);
            if dry_run {
                let tty = screen::on(1); let mut o = std::io::BufWriter::new(stdout.lock());
                for n in &r.names { if json { let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("file", n); j.line(); o.write_all(&b)? } else { o.write_all(&printable(n, tty))?; o.write_all(b"\n")? } } o.flush()?;
            }
            let mut what = vec![]; for (n, t) in [(r.files, "file"), (r.folders, "folder"), (r.links, "link")] { if n > 0 { what.push(glasspack::util::count(n, t)) } } let what = what.join(", ");
            if dry_run { if !json { next(&[format!("nothing was changed; without --dry-run it removes {what}, {}", show(r.bytes))]) } return Ok(0) }
            if json { record(&|j| { j.str("archive", bytes(&archive)).num("files", r.files).num("folders", r.folders).num("links", r.links).num("bytes", r.bytes).num("spare", r.spare); })? }
            else { say!("{}: removed {what}, {}; about {} of the archive is not used now, until: glass compact {}", archive.display(), show(r.bytes), show(r.spare), on_disk(&archive)) } Ok(0)
        }
        Cmd::Compact { archive, output, drop_unfinished, limits } => {
            glasspack::mem::HUGE_PAGES.store(true, std::sync::atomic::Ordering::Relaxed);
            let r = change::compact(&archive, output.as_deref(), drop_unfinished, &limits.get()?).map_err(|e| if matches!(e.code, "damaged" | "newer") && !["changed", "as it is"].iter().any(|w| e.msg.ends_with(w)) { Error { msg: format!("{}; nothing was changed", e.msg), ..e } } else { e })?; notes(&r.notes); let to = output.as_ref().unwrap_or(&archive); let after = r.after.unwrap_or(r.before);
            if json { record(&|j| { j.str("archive", bytes(to)).num("before", r.before).num("after", after).raw("checked", if r.after.is_some() { "true" } else { "false" }).raw("changed", if r.after.is_some() { "true" } else { "false" }); })? }
            else if r.after.is_none() { say!("{}: nothing to gain, left as it is; {}; its files were not checked, to do that: glass verify {}", archive.display(), show(r.before), on_disk(&archive)) } else { say!("{}: {} -> {} in {:.2} s", to.display(), show(r.before), show(after), started.elapsed().as_secs_f64()) } Ok(0)
        }
        Cmd::Merge { archives, output, on_conflict, prefix, force, limits } => {
            let archives = stars(archives)?;
            if !prefix.is_empty() && prefix.len() != archives.len() { return Err(Error::new("usage", format!("--prefix is there {}, but {} to be merged", if prefix.len() == 1 { "once".into() } else { format!("{} times", prefix.len()) }, if archives.len() == 1 { "1 archive is".into() } else { format!("{} archives are", archives.len()) })).fix("give it once for each archive, in their order; '' stands for the top: --prefix a --prefix ''")) }
            let prefix = prefix.iter().map(|p| add::folder_name("--prefix", p)).collect::<Result<Vec<_>>>()?; let conflict = match &on_conflict[..] { "keep-first" => change::Conflict::First, "keep-last" => change::Conflict::Last, _ => change::Conflict::Error };
            let r = change::merge(&archives, &output, &change::Merge { prefix, conflict, force, limits: limits.get()? })?; notes(&r.notes);
            if json { record(&|j| { j.str("archive", bytes(&output)).num("inputs", archives.len() as u64).num("files", r.files).num("bytes", r.bytes).num("packed", r.size).num("same", r.same).num("chosen", r.chosen).num("shared", r.shared).num("spare", r.spare); })? }
            else {
                let mut more = String::new(); if r.same > 0 { more += &format!(", {} in more than one archive with the same content", r.same) } if r.chosen > 0 { more += &format!(", {} taken from the {}", r.chosen, if conflict == change::Conflict::First { "first" } else { "last" }) } if r.shared > 0 { more += &format!(", {} with the content of another", r.shared) }
                say!("{}: {}, {}{more}; {} -> {} in {:.2} s", output.display(), glasspack::util::count(r.files, "file"), show(r.bytes), show(r.inputs), show(r.size), started.elapsed().as_secs_f64())
            }
            if r.spare > r.size / 50 { next(&[format!("about {} of it is not used, for files were left out; to give it back: glass compact {}", show(r.spare), on_disk(&output))]) } Ok(0)
        }
        Cmd::Unpack { archive, globs, output, partial, progress, limits } => {
            let mode = progress.get(json)?;
            let (l, (archive, globs)) = (limits.get()?, target(archive, globs)?);
            if output.as_ref().is_some_and(|o| o.as_os_str() == "-") { let one = [&["cat".into(), archive.clone().into()], &globs[..]].concat(); let some = listing(&archive, l.memory).is_ok_and(|a| named(&a, &archive, &globs, "cat", false, false).is_ok()); return Err(Error::new("usage", "-o names a folder; one that is called - is written ./-").fix("to print files, not to restore them: glass cat ARCHIVE FILE").run(some.then_some(Run::Words(one)))) }
            let a = open(&archive, l.memory)?; let globs = slashes(&a, &globs); let m = chosen(&a, &archive, &globs)?;
            let want = |e: &Entry| m(a.index.path(e));
            // app.log.glass with nothing but app.log in it is that file, not a folder
            if let ([e], None) = (&a.index.entries[..], &output) { let p = a.index.path(e); if matches!(e.kind, Kind::File(_)) && !p.contains(&b'/') && archive.file_name().and_then(|n| n.as_encoded_bytes().strip_suffix(b".glass")) == Some(p) {
                let file = &*os::path_of(p).map_err(|why| Error::new("name", format!("{}: {why}", String::from_utf8_lossy(p))).fix("to read it: glass cat ARCHIVE"))?; let fix = |e: Error| if e.code == "exists" { e.fix(format!("move it away, or unpack into a folder: glass unpack {} -o FOLDER", on_disk(&archive))) } else { e };
                let r = { let _shown = progress::show(mode); a.unpack_file(e, file, &l) };
                let n = match r { Err(e) if matches!(e.code, "damaged" | "newer") => {
                    let v = a.survey(&l, &|_| true)?; let some = v.iter().any(|h| !h.good().is_empty()); if v.is_empty() || !(partial && some) { return Err(if v.is_empty() { e } else { a.none_whole(&v, some) }) }
                    let to = a.unpack_part(&v[0], file, &l)?; let v: Vec<_> = v.into_iter().map(|h| (h, Some(bytes(&to).to_vec()))).collect(); return partly(&a, &archive, &v, 0, partial, json)
                } r => r.map_err(fix)? }; notes(&n);
                if json { record(&|j| { j.str("folder", b".").str("file", p).num("files", 1).num("bytes", e.size); })? } else { say!("{}: {} in {}", file.display(), show(e.size), speed(e.size)) } return Ok(cut_short(&a, &archive, &l, json))
            } }
            let into = output.is_some(); // a folder that was not named is never mixed with what is there
            let dest = match output { Some(o) => o, None => {
                let n = archive.file_name().unwrap_or_default().as_encoded_bytes(); let s = n.strip_suffix(b".glass").filter(|s| !s.is_empty()).ok_or_else(|| Error::new("name", "cannot tell which folder to create").fix("name it with -o"))?;
                PathBuf::from(os::word(s))
            } };
            let r = { let _shown = progress::show(mode); a.unpack(&dest, &want, into, partial, &l)? }; let (n, size) = (r.files, r.bytes); notes(&r.notes); notes(&r.refused.iter().map(|x| format!("not unpacked: {x}")).collect::<Vec<_>>());
            if !json { say!("{}: {}, {} in {}", dest.display(), glasspack::util::count(n as u64, "file"), show(size), speed(size)) }
            let end = if r.lost.is_empty() { Ok(0) } else { partly(&a, &archive, &r.lost, n, partial, json) }?; if json { record(&|j| { j.str("folder", bytes(&dest)).num("files", n as u64).num("bytes", size); })? } Ok(end.max(cut_short(&a, &archive, &l, json)).max(!r.refused.is_empty() as u8))
        }
        Cmd::Cat { archive, paths, lines, limits } => {
            let (l, (archive, paths)) = (limits.get()?, target(archive, paths)?); let a = open(&archive, l.memory)?; let files = named(&a, &archive, &paths, "cat", false, cli.one)?;
            let want = files.iter().map(|&file| { let (from, to) = match &lines { Some(s) => line_range(s, a.index.all_lines(&a.index.entries[file as usize]))?, None => (1, u64::MAX) }; Ok(walk::Want { file, from, to }) }).collect::<Result<Vec<_>>>()?;
            print_lines(&a, &archive, &want, false, json, &l)?; let (n, none) = lines.map_or((None, false), |s| beyond(&a, &archive, &want, &s)); next(n.as_slice()); Ok(none as u8)
        }
        Cmd::Head { archive, paths, n, limits } => {
            let (l, (archive, paths)) = (limits.get()?, target(archive, paths)?); let a = open(&archive, l.memory)?; let files = named(&a, &archive, &paths, "head", false, cli.one)?;
            let want: Vec<_> = files.iter().map(|&file| walk::Want { file, from: 1, to: match n { Count::Lines(n) => n, Count::But(n) => a.index.all_lines(&a.index.entries[file as usize]).saturating_sub(n), Count::From(_) => 0 } }).collect();
            print_lines(&a, &archive, &want, want.len() > 1, json, &l)?; Ok(0)
        }
        Cmd::Tail { archive, paths, n, limits } => {
            let (l, (archive, paths)) = (limits.get()?, target(archive, paths)?); let a = open(&archive, l.memory)?; let files = named(&a, &archive, &paths, "tail", false, cli.one)?;
            if matches!(n, Count::Lines(0) | Count::But(0)) { return Ok(0) } // nothing, and as GNU tail no names either
            let want: Vec<_> = files.iter().map(|&file| walk::Want { file, from: match n { Count::Lines(n) | Count::But(n) => (a.index.all_lines(&a.index.entries[file as usize]) + 1).saturating_sub(n), Count::From(n) => n }.max(1), to: u64::MAX }).collect();
            print_lines(&a, &archive, &want, want.len() > 1, json, &l)?; Ok(0)
        }
        Cmd::Slice { archive, paths, lines, limits } => {
            let (l, (archive, paths)) = (limits.get()?, target(archive, paths)?); let a = open(&archive, l.memory)?; let files = named(&a, &archive, &paths, &format!("slice -L {}", shell(Path::new(&lines))), false, cli.one)?;
            let want = files.iter().map(|&file| { let (from, to) = line_range(&lines, a.index.all_lines(&a.index.entries[file as usize]))?; Ok(walk::Want { file, from, to }) }).collect::<Result<Vec<_>>>()?;
            print_lines(&a, &archive, &want, want.len() > 1, json, &l)?; let (n, none) = beyond(&a, &archive, &want, &lines); next(n.as_slice()); Ok(none as u8)
        }
        Cmd::Wc { archive, paths, fast, lines: only, limits } => {
            let (l, (archive, paths)) = (limits.get()?, target(archive, paths)?); let a = listing(&archive, l.memory)?; let files = named(&a, &archive, &paths, "wc", true, cli.one)?;
            let words = if fast || only { None } else { Some(walk::count_words(&a, &files, &l)?) }; let of = |f: u32| { let e = &a.index.entries[f as usize]; (a.index.lines(e), e.size) };
            let (lines, size) = files.iter().map(|&f| of(f)).fold((0, 0), |s, x| (s.0 + x.0, s.1 + x.1)); let w = size.to_string().len(); // GNU wc makes all columns as wide as the number of bytes
            let tty = screen::on(1); let mut o = std::io::BufWriter::new(stdout.lock());
            let mut table = tty.then(|| Table::new(None, 0)); if let Some(t) = &mut table { t.start([Some("lines"), words.is_some().then_some("words"), (!only).then_some("bytes"), Some("name")].into_iter().flatten().map(|n| n.as_bytes()), b',', &mut vec![]) }
            let mut row = |name: Option<&[u8]>, (lines, size): (u64, u64), words: Option<u64>| -> Result<()> {
                if json { let mut b = vec![]; let mut j = Obj::new(&mut b); match name { Some(n) => j.str("file", n), None => j.num("files", files.len() as u64) }; j.num("lines", lines); if let Some(n) = words { j.num("words", n); } if !only { j.num("bytes", size); } j.line(); return Ok(o.write_all(&b)?) }
                if let Some(t) = &mut table { let mut b = vec![]; t.cells([Some(lines), words, (!only).then_some(size)].into_iter().flatten().map(|n| n.to_string().into()).chain([printable(name.unwrap_or(b"total"), tty).into_owned()]).collect(), &mut b); if name.is_none() || files.len() == 1 { t.end(&mut b) } return Ok(o.write_all(&b)?) }
                let w = if only && files.len() == 1 { 0 } else { w }; write!(o, "{lines:w$} ")?; if let Some(n) = words { write!(o, "{n:w$} ")? } if !only { write!(o, "{size:w$} ")? } o.write_all(&printable(name.unwrap_or(b"total"), tty))?; Ok(o.write_all(b"\n")?)
            };
            for (i, &f) in files.iter().enumerate() { row(Some(a.index.path(&a.index.entries[f as usize])), of(f), words.as_ref().map(|w| w[i]))? }
            if files.len() > 1 { row(None, (lines, size), words.as_ref().map(|w| w.iter().sum()))? }
            o.flush()?; Ok(0)
        }
        Cmd::Ls { archive, globs, long, memory } => {
            let (archive, globs) = target(archive, globs)?; let a = listing(&archive, memory.get()?)?; let globs = slashes(&a, &globs); let m = chosen(&a, &archive, &globs)?;
            let mut v: Vec<&Entry> = a.index.entries.iter().filter(|e| m(a.index.path(e)) && (e.kind != Kind::Dir || long)).collect();
            v.sort_unstable_by_key(|e| a.index.path(e));
            let tty = screen::on(1); let mut o = std::io::BufWriter::new(stdout.lock());
            let mut table = (long && tty).then(|| Table::new(None, 0)); let mut b = vec![]; if let Some(t) = &mut table { t.start(["bytes", "lines", "changed (UTC)", "name"].iter().map(|n| n.as_bytes()), b',', &mut b) }
            for e in v {
                if let Some(t) = &mut table {
                    let mut n = printable(a.index.path(e), tty).into_owned(); match e.kind { Kind::Dir => n.push(b'/'), Kind::Link => { n.extend(b" -> "); n.extend_from_slice(&printable(a.index.target(e), tty)) } _ => {} } let file = matches!(e.kind, Kind::File(_)); let when = date(e.meta.mtime).replace('T', " ").replace('Z', "");
                    t.cells(vec![if file { e.size.to_string() } else { String::new() }.into(), if file { a.index.lines(e).to_string() } else { String::new() }.into(), when.into(), n], &mut b); o.write_all(&b)?; b.clear(); continue
                }
                if json {
                    let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("file", a.index.path(e));
                    match e.kind { Kind::File(c) => { j.str("type", b"file").str("kind", c.name().as_bytes()).num("bytes", e.size).num("lines", a.index.lines(e)); } Kind::Dir => { j.str("type", b"folder"); } Kind::Link => { j.str("type", b"link").str("target", a.index.target(e)); } }
                    j.str("modified", date(e.meta.mtime).as_bytes()); j.line(); o.write_all(&b)?; continue;
                }
                if long { write!(o, "{:>12} {:>10} {} ", e.size, a.index.lines(e), date(e.meta.mtime))? }
                o.write_all(&printable(a.index.path(e), tty))?;
                if long { match e.kind { Kind::Dir => o.write_all(b"/")?, Kind::Link => { o.write_all(b" -> ")?; o.write_all(&printable(a.index.target(e), tty))? } _ => {} } }
                o.write_all(b"\n")?;
            }
            if let Some(t) = &mut table { t.end(&mut b); o.write_all(&b)? } o.flush()?; Ok(0)
        }
        Cmd::Grep { pattern, archive, globs, ignore_case, fixed, word, invert, count, files, context, after_context, before_context, page, width, bare, plain, limits, .. } => {
            os::give_back_from(1 << 20); // searching allocates per column
            let (l, (archive, globs)) = (limits.get()?, target(archive, globs)?); let p = grep::Pattern::new(&pattern, grep::How { ignore_case, fixed, word })?;
            let a = open(&archive, l.memory).map_err(|e| if pattern.ends_with(".glass") && Path::new(&pattern).is_file() && !bytes(&archive).ends_with(b".glass") { let f = format!("the pattern comes first: glass grep {} {}", shell(&archive), shell(Path::new(&pattern))); let mut v = typed(); if let (Some(i), Some(j)) = (v.iter().position(|a| **a == *pattern), v.iter().position(|a| a == archive.as_os_str())) { v.swap(i, j) } e.fix(f).run(Run::Words(v)) } else { e })?;
            let (list, binary) = text_files(&a, &archive, &globs)?;
            let o = grep::Options { invert, count, names: files, before: before_context.unwrap_or(context).min(1 << 40), after: after_context.unwrap_or(context).min(1 << 40), limit: page.limit, skip: page.skip, width, bare, json, tty: screen::on(1), plain };
            let s = grep::grep(&a, &list, &p, &o, &l, &mut stdout.lock())?; notes(&s.notes);
            not_text(binary);
            if count && s.files > 1 { notes(&[format!("{} in {}", glasspack::util::count(s.lines, "line"), glasspack::util::count(s.files, "file"))]) }
            if s.lines == 0 && !invert {
                if !fixed && [r"\|", r"\(", r"\)", r"\+", r"\{"].iter().any(|x| pattern.contains(x)) { next(&["no line matches; | ( ) + { } work without a backslash here, and with one they stand for themselves".into()]) }
                else if !ignore_case && pattern.contains(char::is_alphabetic) { next(&["no line matches; -i also finds other upper and lower case".into()]) }
            }
            if let (true, Some(n)) = (s.cut, page.limit) { next(&[format!("stopped after {}; --skip {} shows the next, without -m come all, -c only counts", glasspack::util::count(n, if files { "file" } else { "line" }), page.skip.saturating_add(n))]) }
            else if s.shortened > 0 { notes(&[format!("{} shortened; without --width they are whole", if s.shortened == 1 { "1 long line was".into() } else { format!("{} long lines were", s.shortened) })]) }
            Ok((s.lines == 0) as u8)
        }
        Cmd::Query { archive, globs, r#where, select, count, sort, count_by, avg, std, percentile, parse, header, page, format, plain, limits } => {
            os::give_back_from(1 << 20);
            if let (true, Some(f)) = (json, format.as_deref().filter(|f| *f != "jsonl")) { return Err(Error::new("usage", format!("--json and --format {f} ask for different things")).fix("leave one of the two out")) }
            if let (true, Some(f)) = (count, format.as_deref().filter(|f| *f != "jsonl")) { return Err(Error::new("usage", format!("--format {f} has no effect together with --count (-c): it prints one number")).fix("leave one of the two out")) }
            let columns = matches!(format.as_deref(), Some("table" | "csv")); let (rows_json, table) = (json || format.as_deref() == Some("jsonl"), format.as_deref() == Some("table") || format.is_none() && screen::on(1));
            let (l, (archive, globs)) = (limits.get()?, target(archive, globs)?); let mut names = query::expr::Names::default();
            let filter = r#where.map(|w| query::expr::parse(&w, &mut names).map_err(|e| unquoted(e, &w))).transpose()?;
            let grouped = count_by.is_some(); let mut by = None;
            let mut select = select.or(count_by).map(|s| query::expr::list(&s)?.into_iter().map(|n| { let c = names.col(&n)?; Ok((n, c)) }).collect::<Result<Vec<_>>>()).transpose()?;
            let stats = query::stats::Stats::new(avg.as_deref(), std.as_deref(), &percentile, &mut names)?; let mut by_stat = None;
            if !stats.list.is_empty() {
                if let (false, Some(o)) = (grouped, [(sort.is_some(), "--sort"), (page.limit.is_some(), "-m"), (page.skip > 0, "--skip")].iter().find(|x| x.0)) { return Err(Error::new("usage", format!("{} has no effect here: without --count-by, --avg, --std and --percentile give one row", o.1)).fix("leave it out, or say with --count-by COLUMNS what the groups are")) }
                if let Some(s) = select.iter().flatten().find_map(|s| stats.list.iter().find(|x| x.name == s.0)) { return Err(Error::new("column", format!("two columns of the answer would be called {}", s.name)).fix("leave one of the two out")) }
                select.get_or_insert_default();
            }
            if grouped { by = Some(if select.iter().flatten().any(|s| s.0 == "count") { "_count" } else { "count" }) }
            let sort = sort.map(|s| -> Result<_> {
                let (n, down) = query::expr::order(&s)?; if by == Some(&n[..]) { return Ok((None, down)) } if let Some(i) = stats.list.iter().position(|s| s.name == n) { by_stat = Some((i, down)); return Ok((None, true)) } let c = names.col(&n)?;
                if grouped && !select.iter().flatten().any(|s| s.1 == c) { return Err(Error::new("column", format!("--sort '{n}' is not among the columns of --count-by")).fix(format!("sort by one of them, or by {}", std::iter::once(by.unwrap()).chain(stats.list.iter().map(|s| &s.name[..])).collect::<Vec<_>>().join(", ")))) } Ok((Some(c), down))
            }).transpose()?;
            let parse = parse.map(|t| -> Result<_> {
                let p = grep::Pattern::new(&query::template(&t)?, Default::default()).map_err(|e| if e.fix.is_some() { e.fix("this is a regular expression with (?P<name>...); a template is written like 'took {ms} ms on {host}'") } else { e })?;
                if !count && !rows_json && select.is_none() { // the parts that have a name, as JSON has them; without any, the lines
                    let n: Vec<String> = p.names().map(|x| x.1.to_string()).collect();
                    if n.is_empty() { if columns { select = Some(vec![("_text".into(), names.col("_text")?)]) } }
                    else { select = Some(n.into_iter().map(|n| { let c = names.data(&n)?; Ok((n, c)) }).collect::<Result<Vec<_>>>().map_err(|e| e.fix("name those you want with --select, or use --json"))?) } }
                let groups = names.0.iter().map(|n| p.names().find(|x| x.1 == n).map(|x| Some(x.0)).ok_or_else(|| Error::new("no-column", format!("--parse does not name '{n}'")).fix(format!("it names: {}", p.names().map(|x| x.1).collect::<Vec<_>>().join(", "))))).collect::<Result<Vec<_>>>()?;
                Ok((p, groups))
            }).transpose()?;
            let a = open(&archive, l.memory)?;
            let (list, binary) = text_files(&a, &archive, &globs).map_err(|e| match globs.last() { Some(g) if count && e.code == "no-match" && !g.to_string_lossy().contains(['*', '.', '/', '=', '<', '>']) => e.fix(format!("--count takes no column; how often each value of a column occurs: --count-by {}", shell(Path::new(g)))), _ => e })?; not_text(binary);
            let q = query::rows::Query { extra: Default::default(), names, filter, select, json: rows_json, count, table, window: table && format.is_none(), columns, commas: format.as_deref() == Some("csv"), parse, limit: page.limit.filter(|_| !count), skip: if count { 0 } else { page.skip }, plain, sort, by, stats, by_stat, seen: Default::default(), lines: Default::default(), fits: Default::default(), objects: Default::default(), almost: Default::default() };
            let look = |t: &str| t.replace("glass schema ARCHIVE FILE", &format!("glass schema {}{}", shell(&archive), globs.iter().map(|g| format!(" {}", on_disk(Path::new(g)))).collect::<String>())); // what it is, only this place knows
            let s = query::query(&a, &list, &q, header.map(|h| h == "yes"), &l, &mut stdout.lock()).map_err(|mut e| { e.fix = e.fix.map(|f| look(&f)); e })?; notes(&s.notes.iter().map(|n| look(n)).collect::<Vec<_>>());
            if s.no_columns > 0 { notes(&[format!("{} neither CSV nor JSON and left out; --parse reads such files", if s.no_columns == 1 { "1 file is".into() } else { format!("{} files are", s.no_columns) })]) }
            if screen::on(2) { notes(&s.fit) } let most = page.limit.unwrap_or(u64::MAX);
            if let (true, Some(n)) = (s.cut, s.of) { next(&[format!("{most} of {n} {} shown; --skip {} shows the next, without -m come all", if grouped { "different values" } else { "rows" }, page.skip.saturating_add(most))]) }
            else if s.cut { next(&[format!("stopped after {}; --skip {} shows the next, without -m come all, --count only counts", glasspack::util::count(most, "row"), page.skip.saturating_add(most))]) }
            Ok((s.found == 0) as u8)
        }
        Cmd::Schema { archive, globs, header, all, limits } => {
            let (l, (archive, globs)) = (limits.get()?, target(archive, globs)?); let a = open(&archive, l.memory)?; let (list, binary) = text_files(&a, &archive, &globs)?; not_text(binary);
            let look = |o: &mut dyn Write| glasspack::schema::schema(&a, &list, header.map(|h| h == "yes"), json, screen::on(1).then(|| screen::columns(1)), (!all).then_some(10), &l, o);
            notes(&if screen::on(1) { let mut b = vec![]; let n = look(&mut b)?; let t = String::from_utf8_lossy(&b); screen::page(&t, &t, 1)?; n } else { look(&mut stdout.lock())? }); Ok(0)
        }
        Cmd::Info { archive, memory } => { let a = listing(&archive, memory.get()?)?; info(&archive, &a, json)?; if let Some(u) = a.index.unknown() { notes(&[u]) } Ok(0) }
        Cmd::Help { command, all } => {
            if let Some(t) = command.as_deref().and_then(|n| if n == "examples" { examples("") } else { section(if n == "agent" { "agents" } else { n }).filter(|_| n.starts_with("agent")).map(|t| t.into()) }) { let t: String = t; page(&t, &t, 1)?; return Ok(0) }
            let mut c = if all { <Cli as clap::CommandFactory>::command() } else { commands() }; c.build();
            if let Some(n) = command { let s = c.find_subcommand_mut(&n).ok_or_else(|| Error::new("help", format!("there is no command {n}")).fix("see: glass help"))?; let t = s.render_long_help(); page(&t.to_string(), &t.ansi().to_string(), 1)?; return Ok(0) }
            let h = c.render_help(); let (mut t, mut m) = (h.to_string(), h.ansi().to_string()); if all { for s in c.get_subcommands_mut().filter(|s| s.get_name() != "help") { let h = s.render_help(); t += &format!("\n--- {h}"); m += &format!("\n--- {}", h.ansi()) } } page(&t, &m, 1)?; Ok(0)
        }
        Cmd::Verify { archives, limits } => {
            let l = limits.get()?; let dirs = |v: &[PathBuf]| v.iter().filter(|p| p.is_dir()).count();
            let one_kind = |v: &[PathBuf]| if v.len() > 2 && !matches!(dirs(v), n if n == 0 || n == v.len()) { Err(Error::new("usage", "a folder is compared with one archive, and here are several").fix("one archive and its whole folder: glass verify ARCHIVE FOLDER; one file: glass cat ARCHIVE FILE | cmp - FILE; all archives in folders: give only folders")) } else { Ok(()) };
            one_kind(&archives)?; let mut given = stars(archives)?; one_kind(&given)?; let dirs = dirs(&given); // as it was typed first: `ARCHIVE FOLDER *.log` means files in the archive
            let named = |p: &Path| bytes(p).to_ascii_lowercase().ends_with(b".glass") || std::fs::metadata(p).is_ok_and(|m| m.is_file()) && os::open_at_once(p).is_ok_and(|f| glasspack::format::like_archive(&f).unwrap_or(false));
            // one alone, or one and what it is compared with; two that are the wrong way round are told so below
            let pair = given.len() == 2 && dirs < 2 && (dirs == 1 || !named(&given[1]));
            if dirs > 0 && !pair {
                let (list, links, closed) = archives_in(&given); let few = |v: &[String]| format!("{}{}", v[..v.len().min(5)].join(", "), if v.len() > 5 { format!(", and {} more", v.len() - 5) } else { String::new() });
                if !links.is_empty() { notes(&[format!("{} not followed: {}", if links.len() == 1 { "1 link to a folder was".into() } else { format!("{} links to folders were", links.len()) }, few(&links))]) }
                if !closed.is_empty() { notes(&[format!("{}, so archives may be missing here: {}", if closed.len() == 1 { "1 link leads to where nobody could look".into() } else { format!("{} links lead to where nobody could look", closed.len()) }, few(&closed))]) }
                if given.len() > 1 || !matches!(&list[..], [(_, Some(e))] if e.code == "no-file") { return many(list, &l, json, &notes) } // a folder without archives: what is meant may stand beside it
            } else if given.len() > 1 && !pair { return many(given.into_iter().map(|p| (p, None)).collect(), &l, json, &notes) }
            let folder = if pair { given.pop() } else { None }; let archive = given.pop().expect("one is required"); let a = Archive::open(&archive, l.memory).map_err(|e| match &folder { Some(f) if archive.is_dir() && f.is_file() => e.fix(format!("the archive comes first: glass verify {} {}", shell(f), shell(&archive))), _ => e })?; if a.busy { notes(&[a.note().unwrap()]) }
            let r = match &folder { Some(f) => compare::compare(&a, &archive, f, &l).map(Some), None => { let n = a.verify(&l, &|| Box::new(|_, _, _| Ok(()))); n.map(|n| { notes(&n); None }) } };
            if let Some(u) = a.index.unknown() { notes(&[u]) }
            let r = match r { Ok(r) => r, Err(e) => {
                let e = Error { fix: e.fix.map(|f| f.replace("compact ARCHIVE", &format!("compact {}", shell(&archive)))), ..e }; if !matches!(e.code, "damaged" | "newer") { return Err(e) }
                let v = a.survey(&l, &|_| true)?; if v.is_empty() { return Err(e) }
                let tty = screen::on(1); let mut o = std::io::BufWriter::new(stdout.lock());
                if json { for h in &v { let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("file", a.index.path(&a.index.entries[h.entry])); h.json(&mut j); j.line(); o.write_all(&b)? } }
                else { for (what, name, text) in holes::table(&a.index, &v) { o.write_all(what.as_bytes())?; o.write_all(&printable(&name, tty))?; o.write_all(text.as_bytes())?; o.write_all(b"\n")? } }
                o.flush()?; let all = a.index.entries.iter().filter(|e| matches!(e.kind, Kind::File(_))).count(); let newer = v.iter().all(|h| h.newer); let some = v.iter().any(|h| !h.good().is_empty());
                let more = if let Some(h) = a.index.harm { format!("; {h}") } else if a.torn > 0 && !a.busy { format!("; also, its end is not complete, and {}", add::end_of(&a, l.memory)) } else { String::new() };
                return Err(Error::new(if newer { "newer" } else { "damaged" }, holes::count_of(&v, all) + &more).fix(format!("{}{}{}", if newer { "update glasspack" } else { ANOTHER },
                    match (v.len() < all, some) { (true, _) => format!("; from this one, glass unpack {} restores the good files{}", on_disk(&archive), if some { ", and with --partial also the good parts of the others" } else { "" }), (false, true) => format!("; from this one, glass unpack {} --partial writes the good parts", on_disk(&archive)), _ => String::new() }, holes::example(&a.index, &archive, v.iter()).map_or(String::new(), |x| format!("; good lines can be read, for example: {x}")))))
            } };
            if let (Some(r), Some(folder)) = (r, folder) { return compared(&a, &archive, &folder, r, json, &notes) }
            let (n, b) = a.index.entries.iter().filter(|e| matches!(e.kind, Kind::File(_))).fold((0, 0), |(n, b), e| (n + 1, b + e.size));
            if json { record(&|j| { j.str("archive", bytes(&archive)).raw("ok", "true").num("files", n).num("bytes", b); })? } else { say!("{}: ok, {}, {} checked in {}", archive.display(), glasspack::util::count(n, "file"), show(b), speed(b)) }
            Ok(0)
        }
    }
}
/// What `unpack` says of files that are damaged, each with the name under which its good parts were written. The good files are there, so this is not a failure as a whole: exit code 1, as when `pack` skips some.
fn partly(a: &Archive, archive: &Path, lost: &[(holes::Hurt, Option<Vec<u8>>)], good: usize, partial: bool, json: bool) -> Result<u8> {
    let name = |h: &holes::Hurt| String::from_utf8_lossy(a.index.path(&a.index.entries[h.entry])).into_owned(); let (n, all) = (lost.len(), glasspack::util::count((good + lost.len()) as u64, "file")); let newer = lost.iter().all(|x| x.0.newer);
    if json { for (h, p) in lost { let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("file", a.index.path(&a.index.entries[h.entry])); h.json(&mut j); if let Some(p) = p { j.str("partial", p); } j.line(); std::io::stdout().write_all(&b)? } } else {
        let rows: Vec<(String, String)> = lost.iter().take(3).map(|(h, p)| match p { Some(p) => (format!("partial: {}", String::from_utf8_lossy(p)), h.partial()), None if partial => (format!("not written: {}", name(h)), "nothing of it is good".into()), None => (format!("{}: {}", if h.newer { "needs a newer glasspack" } else { "damaged" }, name(h)), h.text()) }).collect();
        let wide = rows.iter().map(|r| screen::width(&r.0)).max().unwrap_or(0).min(50); let mut v: Vec<String> = rows.iter().map(|(a, b)| format!("{a}{}  {b}", " ".repeat(wide.saturating_sub(screen::width(a))))).collect();
        if n > 3 { v.push(format!("and {} more; all of them: glass verify {}", n - 3, on_disk(archive))) } screen::notes(screen::Part::Fact, &v)
    }
    let parts = lost.iter().filter(|x| x.1.is_some()).count(); let some = lost.iter().any(|x| !x.0.good().is_empty()); let what = if newer { format!("{n} of {all} {} a newer glasspack", if n == 1 { "needs" } else { "need" }) } else { format!("the archive is damaged: {n} of {all} could not be restored") };
    let msg = if partial && parts > 0 { format!("{what}; {}", match lost { [(_, Some(p))] => format!("its good parts are in {}", String::from_utf8_lossy(p)), _ => format!("the good parts of {parts} were written as NAME.partial") }) } else if newer { what } else { format!("{what}: {}{}", lost.iter().take(3).map(|x| name(&x.0)).collect::<Vec<_>>().join(", "), if n > 3 { ", ..." } else { "" }) };
    let read = if partial { None } else { holes::example(&a.index, archive, lost.iter().map(|x| &x.0)) }.map_or(String::new(), |x| format!("; good lines can be read, for example: {x}"));
    let _ = failed(&Error::new(if newer { "newer" } else { "damaged" }, msg).fix(format!("{}{}{read}", if newer { "update glasspack" } else { ANOTHER }, if some && !partial { "; --partial also writes the good parts of these files" } else { "" })), json); Ok(1)
}
/// After `unpack` of an archive without its end: what it had is there, but that must not look like all.
fn cut_short(a: &Archive, archive: &Path, l: &Limits, json: bool) -> u8 { a.unfinished(archive, l.memory, if a.index.older { "what was unpacked is an older state of it" } else { "what was unpacked is the archive as it was before" }).map_or(0, |e| { let _ = failed(&e, json); 1 }) }
/// `--where status >= 500` without quotes: the condition is one word, the shell or the list of files got the rest.
fn unquoted(e: Error, w: &str) -> Error {
    if e.code != "where" || w.is_empty() || !w.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.[]-".contains(&c)) { return e }
    let e = Error::new("where", format!("the condition is only '{w}', without an operator and a value")); let t = typed(); let good = |c: &str| query::expr::parse(c, &mut Default::default()).is_ok();
    let file = os::stdout_file().and_then(|p| Some(p.file_name()?.to_str()?.to_string())); // where a > would have sent the output
    let i = t.windows(2).position(|x| (x[0] == "--where" || x[0] == "-w") && x[1] == w).map(|i| i + 2); let rest: Vec<&str> = i.map_or(&[][..], |i| &t[i..]).iter().map_while(|a| a.to_str().filter(|a| !a.starts_with('-'))).collect();
    let took = file.filter(|f| f == "=" || f.parse::<f64>().is_ok() && rest.is_empty()); let op = match took.as_deref() { Some("=") => ">= ".into(), Some(f) => format!("> {f}"), None => String::new() };
    let whole = (0..=rest.len()).rev().map(|k| (k, format!("{w} {op}{}", rest[..k].join(" ")).trim_end().to_string())).find(|(_, c)| good(c));
    let because = took.map_or(String::new(), |f| format!("; without them the shell takes > for itself, and has made or emptied the file {f}"));
    match (i, whole) { (Some(i), Some((k, c))) => { let mut v = t; v[i - 1] = c.into(); v.drain(i..i + k); e.fix(format!("put the whole condition in quotes{because}")).run(Run::Words(v)) } _ => e.fix(format!("write it like {w} >= 500 or {w} = 'om2'; in a shell the whole condition stands in quotes")) }
}
/// What `--exclude` left out, if it was given.
fn left(s: &Scan) -> String { if s.leave.is_some() { format!("; left out: {}", s.left.text()) } else { String::new() } }
fn left_json(j: &mut Obj, s: &Scan) { if s.leave.is_some() { j.num("excluded", s.left.files as u64).num("excluded_folders", s.left.folders as u64); } }
/// Files that could not be read: in the line with the result, for the others may have scrolled away, and what to do about it.
fn lost(n: usize) -> String { if n > 0 { format!("; {} could not be read and {} not in it", glasspack::util::count(n as u64, "file"), if n == 1 { "is" } else { "are" }) } else { String::new() } }
fn lost_json(j: &mut Obj, n: usize) { if n > 0 { j.num("unreadable", n as u64); } }
fn unread(n: usize) -> Vec<String> { if n > 0 { vec!["to have the skipped files in it, get the right to read them; to leave them out on purpose: --exclude".into()] } else { vec![] } }
/// `app.log` -> `app.log.glass`
fn glass_name(p: &Path) -> PathBuf { let mut n = p.as_os_str().to_owned(); n.push(".glass"); n.into() }
/// The name for the standard input, if that is one of the paths.
fn stdin_name(paths: &[PathBuf], name: Option<&std::ffi::OsStr>, delete_originals: bool) -> Result<Option<Vec<u8>>> {
    let n = paths.iter().filter(|p| input::is_stdin(p)).count();
    if n == 0 { return if name.is_some() { Err(Error::new("usage", "--name is only for the standard input, and none of the inputs is -").fix("a file goes in under its own name; leave --name out, or give - in its place and its content on the standard input: - --name NAME < FILE")) } else { Ok(None) } }
    if n > 1 { return Err(Error::new("usage", "the standard input can only be read once, but - is there more than once").fix("give - once")) }
    if delete_originals { return Err(Error::new("usage", "--delete-originals deletes originals, and the standard input has none").fix("leave --delete-originals out")) }
    name.map_or(Ok(b"stdin".to_vec()), input::name).map(Some)
}

/// `A.glass:FILE` is the file FILE in A.glass, unless that is what an archive is called; of several that are there the longest name counts. FILE comes before the other names.
fn target(archive: PathBuf, mut paths: Vec<std::ffi::OsString>) -> Result<(PathBuf, Vec<std::ffi::OsString>)> {
    let b = bytes(&archive); let at: Vec<usize> = memchr::memmem::find_iter(b, b".glass:").map(|i| i + ".glass".len()).collect(); let Some(&first) = at.first() else { return Ok((archive, paths)) };
    let path = |b: &[u8]| PathBuf::from(os::word(b)); if std::fs::metadata(&archive).is_ok_and(|m| m.is_file()) { return Ok((archive, paths)) }
    let i = at.iter().rev().copied().find(|&i| std::fs::metadata(path(&b[..i])).is_ok_and(|m| m.is_file())).unwrap_or(first); let (a, f) = (path(&b[..i]), &b[i + 1..]);
    if f.is_empty() { return Err(Error::new("name", format!("no file is named after the colon in {}", archive.display())).fix(format!("the names are shown by: glass ls {}", shell(&a)))) }
    paths.insert(0, os::word(f).to_owned()); Ok((a, paths))
}

/// The files these names and patterns stand for: their numbers in the index, in this order. A name wins over a pattern. Without any: the only file, or, if they are
/// all wanted then, every one. `verb`: the command, for advice. `only`: a folder is an error.
fn named(a: &Archive, archive: &Path, paths: &[std::ffi::OsString], verb: &str, all: bool, only: bool) -> Result<Vec<u32>> {
    let paths = &slashes(a, paths)[..];
    let is_file = |e: &Entry| matches!(e.kind, Kind::File(_)); let files = || a.index.entries.iter().enumerate().filter(|(_, e)| is_file(e)).map(|(i, _)| i as u32);
    if paths.is_empty() {
        let v: Vec<u32> = files().take(if all { usize::MAX } else { 2 }).collect(); if v.is_empty() { return Err(Error::new("no-file", "the archive holds no files")) } if all || v.len() == 1 { return Ok(v) }
        let mut n: Vec<&[u8]> = files().map(|i| a.index.path(&a.index.entries[i as usize])).collect(); n.sort_unstable(); let one = on_disk(Path::new(&*String::from_utf8_lossy(n[0])));
        return Err(Error::new("which", format!("the archive holds {} files, so name one: {}{}", n.len(), n.iter().take(3).map(|p| String::from_utf8_lossy(p)).collect::<Vec<_>>().join(", "), if n.len() > 3 { ", ..." } else { "" })).fix(format!("e.g. glass {} {} {one}{}   or '*' for all of them; glass ls shows the names", verb.split(' ').next().unwrap(), shell(archive), verb.find(' ').map_or("", |i| &verb[i..]))))
    }
    // many names are looked up in one walk through the list; for a few of them a walk each is faster, for it ends where the name is
    let many = paths.len() > 8; let t = Tops::new(paths.iter().filter(|_| many).map(|p| from_top(p))); let mut at = std::collections::HashMap::new(); if many { for (i, e) in a.index.entries.iter().enumerate() { let p = a.index.path(e); t.of(p, &mut |n| { if n.len() == p.len() { at.insert(n, i as u32); } false }); } }
    let place = |b: &[u8]| { let b = b.strip_prefix(b"./").unwrap_or(b); if many { at.get(b).copied() } else { a.index.entries.iter().position(|e| a.index.path(e) == b).map(|i| i as u32) } }; let entry = |b: &[u8]| place(b).map(|i| &a.index.entries[i as usize]); let mut found = vec![];
    for p in paths {
        // a name need not be UTF-8; a pattern must be
        if let Some(i) = place(p.as_encoded_bytes()).or_else(|| place(p.as_encoded_bytes().strip_prefix(b"/")?)).filter(|&i| is_file(&a.index.entries[i as usize])) { found.push(i); continue }
        let n = found.len(); let one = std::slice::from_ref(p); let slash = |mut b: &[u8]| { b = b.strip_prefix(b"./").unwrap_or(b); while let Some(c) = b.strip_prefix(b"/") { b = c } while let Some(c) = b.strip_suffix(b"/") { b = c } entry(b).is_some_and(|e| e.kind == Kind::Dir) }; let folder = slash(p.as_encoded_bytes()); let p = &*p.to_string_lossy();
        if p.contains(['*', '?', '[', '{']) || folder && !only { let m = chosen(a, archive, one)?; found.extend(files().filter(|&i| m(a.index.path(&a.index.entries[i as usize])))) }
        if found.len() > n { continue }
        let q = p.trim_start_matches("./").trim_matches('/');
        let link = entry(q.as_bytes()).filter(|e| e.kind == Kind::Link).map(|e| String::from_utf8_lossy(a.index.target(e)).into_owned());
        return Err(if let Some(t) = link { Error::new("no-file", format!("{q} is a link to {t}")).fix("give the name of the file it leads to") }
            else if folder { Error::new("no-file", if only { format!("{q} is a folder, and this takes one file") } else { format!("the folder {q} holds no files") }).fix(format!("see the names with: glass ls {} {}", shell(archive), shell(Path::new(q)))) }
            else { let (like, run) = suggest(a, p, archive); Error::new("no-file", format!("the archive has no file {p}")).fix(like).run(run) })
    }
    Ok(found)
}

/// What `rm` takes away: numbers of entries. A name is that of a file, link or folder, from the top, a folder with all that is in it; only what is no name is a pattern.
fn leaving(a: &Archive, archive: &Path, paths: &[std::ffi::OsString]) -> Result<Vec<u32>> {
    let paths = &slashes(a, paths)[..];
    let mut gone = vec![false; a.index.entries.len()]; let bare = |p: &'_ std::ffi::OsString| { let b = p.as_encoded_bytes(); let b = b.strip_prefix(b"./").unwrap_or(b); let b = b.strip_prefix(b"/").unwrap_or(b); (b.len() - b.iter().rev().take_while(|&&c| c == b'/').count(), p.len() - b.len()) };
    let cut = |p| { let (n, from) = bare(p); &p.as_encoded_bytes()[from..from + n] };
    // for each name what it is or holds, in one walk through the list
    let t = Tops::new(paths.iter().map(cut)); let mut of: std::collections::HashMap<&[u8], Vec<u32>> = Default::default(); for (i, e) in a.index.entries.iter().enumerate() { t.of(a.index.path(e), &mut |n| { of.entry(n).or_default().push(i as u32); false }); }
    for p in paths {
        let b = cut(p); let folder = p.as_encoded_bytes().ends_with(b"/");
        let mut any = false; let mut take = |i: usize| { gone[i] = true; any = true };
        for &i in of.get(b).into_iter().flatten() { let e = &a.index.entries[i as usize]; if !folder || e.kind == Kind::Dir || a.index.path(e).len() > b.len() { take(i as usize) } }
        if any { continue } let p = &*p.to_string_lossy();
        if p.contains(['*', '?', '[', '{']) { let one; let m = { one = [std::ffi::OsString::from(p)]; chosen(a, archive, &one)? }; for (i, e) in a.index.entries.iter().enumerate() { let q = a.index.path(e);
                // with a slash at the end: folders, and what is in them
                if m(q) && (!folder || e.kind == Kind::Dir || memchr::memchr_iter(b'/', q).any(|k| m(&q[..k]))) { gone[i] = true; any = true } } if any { continue } }
        return Err(Error::new("no-match", format!("the archive has no {} {p}; nothing was removed", if folder { "folder" } else { "file or folder" })).fix(suggest(a, p, archive).0));
    }
    Ok((0..gone.len() as u32).filter(|&i| gone[i as usize]).collect())
}

/// Prints these lines, as they are or as JSON. `names`: a line with the name before each file, as GNU head and tail print it.
fn print_lines(a: &Archive, archive: &Path, want: &[walk::Want], names: bool, json: bool, l: &Limits) -> Result<()> {
    let e = match lines_of(a, want, names, json, l) { Err(e) if e.code == "damaged" => e, r => return r };
    // what is lost, and the good lines nearest to those that were asked for
    let Ok(v) = a.survey(l, &|x| want.iter().any(|w| std::ptr::eq(x, &a.index.entries[w.file as usize]))) else { return Err(e) }; let of = |h: &holes::Hurt| want.iter().find(|w| w.file as usize == h.entry).map(|w| (w.from, w.to));
    let Some((h, (from, to))) = v.iter().filter(|h| !h.newer).filter_map(|h| Some((h, of(h)?))).max_by_key(|(h, (a, b))| h.lost.iter().any(|l| l.0 <= *b && l.1 >= *a)) else { return Err(e) };
    let show = h.near(from, to).and_then(|x| holes::command(&a.index, archive, h, x)).map_or(String::new(), |c| format!("; good lines near it: {c}"));
    Err(Error::new("damaged", format!("{} is damaged: {}", String::from_utf8_lossy(a.index.path(&a.index.entries[h.entry])), h.text())).fix(format!("{ANOTHER}{show}{}", if h.good().is_empty() { format!("; for the other files: glass verify {}", shell(archive)) } else { format!("; to save all good parts as files: glass unpack {} --partial", shell(archive)) })))
}
fn lines_of(a: &Archive, want: &[walk::Want], names: bool, json: bool, l: &Limits) -> Result<()> {
    let stdout = screen::stdout(); let tty = screen::on(1); let mut o = std::io::BufWriter::with_capacity(1 << 16, stdout.lock());
    let path = |k: usize| a.index.path(&a.index.entries[want[k].file as usize]); let mut next = 0; // files whose lines have not begun; one may have none
    let open = std::cell::Cell::new(false); let mut o = Ends { o: &mut o, open: tty.then_some(&open) }; // on a screen a name begins on a line of its own
    let mut begin = |k: usize, o: &mut dyn Write| -> std::io::Result<()> { while next <= k { if names && !json { if open.get() { o.write_all(b"\n")? } if next > 0 { o.write_all(b"\n")? } o.write_all(b"==> ")?; o.write_all(&printable(path(next), tty))?; o.write_all(b" <==\n")? } next += 1 } Ok(()) };
    if want.len() > 1 { // many files may share a block, and many blocks can be unpacked side by side
        let (mut now, mut w) = (None, JsonLines { path: b"", line: 1, held: vec![], most: l.memory / 8, out: &mut o });
        let r = walk::cat(a, want, l, &mut |k, b, last| {
            if now != Some(k) { now = Some(k); begin(k, w.out)?; w.path = path(k); w.line = want[k].from.max(1) }
            if !json { return Ok(w.out.write_all(b)?) } w.write_all(b).map_err(|e| w.why(e))?; if last { w.end()? } Ok(())
        });
        match r { Err(e) if e.code == "memory" && now.is_none() => {} r => { r?; begin(want.len() - 1, &mut o)?; return Ok(o.flush()?) } } // one file after another needs less
    }
    let mut lines = a.lines(l)?;
    for (k, w) in want.iter().enumerate() {
        begin(k, &mut o)?; let (e, r) = (&a.index.entries[w.file as usize], Some((w.from.max(1), w.to))); if w.from > w.to { continue }
        if json { let mut j = JsonLines { path: path(k), line: w.from.max(1), held: vec![], most: l.memory / 8, out: &mut o }; if let Err(e) = lines.cat(e, r, &mut j) { return Err(if j.held.len() > j.most { j.why(std::io::ErrorKind::FileTooLarge.into()) } else { e }) } j.end()? } else { lines.cat(e, r, &mut o)? }
    }
    Ok(o.flush()?)
}
/// Remembers whether what was written ends within a line.
struct Ends<'a, W: Write> { o: &'a mut W, open: Option<&'a std::cell::Cell<bool>> }
impl<W: Write> Write for Ends<'_, W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.write_all(b).map(|_| b.len()) }
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> { if let (Some(x), Some(c)) = (self.open, b.last()) { x.set(*c != b'\n') } self.o.write_all(b) }
    fn flush(&mut self) -> std::io::Result<()> { self.o.flush() }
}
/// Turns the bytes of a file into one JSON record per line.
/// `most`: a longer line is an error, for it is held while it is turned into JSON.
struct JsonLines<'a> { path: &'a [u8], line: u64, held: Vec<u8>, most: usize, out: &'a mut dyn Write }
impl JsonLines<'_> {
    /// The error of a write, if it was a line that is too long.
    fn why(&self, e: std::io::Error) -> Error { if e.kind() != std::io::ErrorKind::FileTooLarge || self.held.len() <= self.most { return e.into() } Error::new("memory", format!("line {} of {} is longer than {}, too long to be made JSON", self.line, String::from_utf8_lossy(self.path), show(self.most as u64))).fix("give a larger --memory, or leave --json out") }
    fn put(&mut self, t: &[u8]) -> std::io::Result<()> { let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("file", self.path).num("line", self.line).str("text", t); j.line(); self.line += 1; self.out.write_all(&b) }
    fn end(&mut self) -> std::io::Result<()> { if self.held.is_empty() { return Ok(()) } let h = std::mem::take(&mut self.held); self.put(&h) }
}
impl Write for JsonLines<'_> {
    fn write(&mut self, x: &[u8]) -> std::io::Result<usize> {
        for l in x.split_inclusive(|&c| c == b'\n') { match l.strip_suffix(b"\n") { None => { self.held.extend_from_slice(l); if self.held.len() > self.most { return Err(std::io::ErrorKind::FileTooLarge.into()) } } Some(t) if self.held.is_empty() => self.put(t)?, Some(t) => { let mut h = std::mem::take(&mut self.held); h.extend_from_slice(t); self.put(&h)? } } }
        Ok(x.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
/// Prints what differs between an archive and a folder.
fn compared(a: &Archive, archive: &Path, folder: &Path, r: compare::Compared, json: bool, notes: &dyn Fn(&[String])) -> Result<u8> {
    use compare::State::*;
    notes(&r.notes); notes(&r.skipped); let tty = screen::on(1); let mut o = std::io::BufWriter::new(screen::stdout().lock());
    for (s, p) in &r.list {
        let (key, text) = match s { Changed => ("changed", "changed"), New => ("new", "not in the archive"), Missing => ("missing", "not in the folder"), Unread => ("unread", "cannot read") };
        if json { let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("file", p).str("state", key.as_bytes()); j.line(); o.write_all(&b)? } else { write!(o, "{text}: ")?; o.write_all(&printable(p, tty))?; o.write_all(b"\n")? }
    }
    let n = |s| r.count(s); let equal = r.list.is_empty() && r.skipped.is_empty(); let held = n(Changed) + n(New) + n(Unread) + r.skipped.len() == 0;
    if json {
        let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("archive", bytes(archive)).str("folder", bytes(folder)).raw("ok", "true").raw("equal", if equal { "true" } else { "false" }).num("same", r.same as u64);
        for (k, s) in [("changed", Changed), ("new", New), ("missing", Missing), ("unread", Unread)] { j.num(k, n(s) as u64); } j.num("touched", r.touched as u64); j.line(); o.write_all(&b)?;
    } else {
        if tty && !r.list.is_empty() { o.write_all(b"\n")? } let (a, f) = (archive.display(), folder.display());
        if equal { writeln!(o, "{a}: ok, and {f} holds the same {}", glasspack::util::count(r.same as u64, "file"))? } else {
            let mut v = vec![format!("{} the same", r.same)]; for (s, t) in [(Changed, "changed"), (New, "not in the archive"), (Missing, "not in the folder"), (Unread, "cannot be read")] { if n(s) > 0 { v.push(format!("{} {t}", n(s))) } }
            writeln!(o, "{a}: ok, but {f} differs: {}{}", v.join(", "), if held { "; all that the folder holds is in the archive" } else { "" })?
        }
    }
    o.flush()?; drop(o);
    if r.touched > 0 { notes(&[format!("{} of the same files {} another time or other permissions than in the archive", r.touched, if r.touched == 1 { "has" } else { "have" })]) }
    if r.common == 0 && !a.index.entries.is_empty() && r.files > 0 { notes(&["no name is on both sides: is this the folder that was packed?".into()]) }
    Ok(!equal as u8)
}
/// The files that patterns stand for, where the shell leaves them as they are.
fn stars(given: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let mut v = vec![]; for p in given { v.extend(os::stands_for(&p).ok_or_else(|| Error::new("no-file", format!("there is no file here that fits {}", p.display())).fix("* stands for any letters, ? for one"))?) } Ok(v)
}
fn bytes(p: &Path) -> &[u8] { p.as_os_str().as_encoded_bytes() }
/// All archives in folders and the folders below them, by name; a folder that cannot be read, or that was given and has none, is an error in the list. And the links to folders; and those of which nobody knows where they lead, with the reason.
fn archives_in(folders: &[PathBuf]) -> (Vec<(PathBuf, Option<Error>)>, Vec<String>, Vec<String>) {
    let (mut v, mut links, mut closed) = (vec![], vec![], vec![]); let gone = std::io::ErrorKind::NotFound;
    for top in folders {
        let before = v.len(); let mut todo = vec![top.clone()]; // the next one last
        while let Some(p) = todo.pop() {
            if p != *top && !std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) { v.push((p, None)); continue }
            let mut inner = vec![]; let r = std::fs::read_dir(&p).and_then(|d| { for e in d {
                let e = e?; let t = e.file_type()?; let q = e.path(); let named = bytes(&q).to_ascii_lowercase().ends_with(b".glass");
                if t.is_dir() || named && !t.is_symlink() { inner.push(q) } else if t.is_symlink() { match std::fs::metadata(&q) { Ok(m) if m.is_dir() => links.push(q.display().to_string()), Err(e) if !named && e.kind() != gone => closed.push(format!("{} ({e})", q.display())), _ if named => inner.push(q), _ => {} } }
            } Ok(()) });
            if let Err(e) = r { let e = io_at(&p)(e); v.push((p, Some(e))) } inner.sort_unstable(); todo.extend(inner.into_iter().rev())
        }
        if v.len() == before { v.push((top.clone(), Some(Error::new("no-file", "there is no file in this folder whose name ends in .glass")))) }
    }
    (v, links, closed)
}
/// `verify` of several archives: a line for each. What is wrong with one does not stop the others.
fn many(list: Vec<(PathBuf, Option<Error>)>, l: &Limits, json: bool, notes: &dyn Fn(&[String])) -> Result<u8> {
    let speed = |t: std::time::Instant, b: u64| { let t = t.elapsed().as_secs_f64(); if t < 0.1 || b < 1_000_000 { format!("{t:.2} s") } else { format!("{t:.2} s, {:.0} MB/s", b as f64 / 1e6 / t) } };
    let (all, start) = (list.len(), std::time::Instant::now()); let (mut files, mut size, mut bad) = (0, 0, vec![]);
    for (p, e) in list {
        let began = std::time::Instant::now(); let mut said = vec![];
        let r = match e { Some(e) => Err(e), None => Archive::open(&p, l.memory).and_then(|a| {
            if a.busy { said.extend(a.note()) } let n = a.verify(l, &|| Box::new(|_, _, _| Ok(()))); said.extend(a.index.unknown()); said.extend(n?);
            Ok(a.index.entries.iter().filter(|e| matches!(e.kind, Kind::File(_))).fold((0u64, 0u64), |(n, b), e| (n + 1, b + e.size)))
        }) };
        let name = p.display().to_string(); notes(&said.iter().map(|n| format!("{name}: {n}")).collect::<Vec<_>>());
        let mut b = vec![]; let mut j = Obj::new(&mut b); if json { j.str("archive", bytes(&p)); }
        match r {
            Ok((n, s)) => { files += n; size += s; if json { j.raw("ok", "true").num("files", n).num("bytes", s); } else { say!("{name}: ok, {}, {} checked in {}", glasspack::util::count(n, "file"), show(s), speed(began, s)) } }
            Err(e) => {
                // `seen`: something is wrong with the archive itself; else nobody could look at it, and how that can be done stands beside it
                let seen = !matches!(e.code, "memory" | "io" | "busy" | "command" | "command-not-allowed"); let msg = e.msg.strip_prefix(&format!("{name}: ")).unwrap_or(&e.msg); let way = e.fix.as_deref().filter(|_| !seen).map(os::typed_here);
                if json { j.raw("ok", "false").str("error", e.code.as_bytes()).str("message", msg.as_bytes()); if let Some(w) = &way { j.str("fix", w.as_bytes()); } } else { say!("{name}: not ok, {msg}{}", way.as_ref().map_or(String::new(), |w| format!("; {w}"))) }
                bad.push((e.code, name, p, seen, e.fix))
            }
        }
        if json { j.line(); std::io::stdout().write_all(&b)? }
    }
    if bad.is_empty() { if !json { say!("{} ok: {}, {} checked in {}", if all == 1 { "1 archive is".into() } else { format!("all {all} archives are") }, glasspack::util::count(files, "file"), show(size), speed(start, size)) } return Ok(0) }
    let code = if bad.iter().any(|b| b.0 == "damaged") { "damaged" } else { bad[0].0 }; let names: Vec<&str> = bad.iter().take(3).map(|b| &b.1[..]).collect(); let first = bad.iter().find(|b| matches!(b.0, "damaged" | "newer" | "unfinished")); let blind = bad.iter().filter(|b| !b.3).count();
    let e = Error::new(code, format!("{} of {} {} not ok: {}{}", bad.len(), glasspack::util::count(all as u64, "archive"), if bad.len() == 1 { "is" } else { "are" }, names.join(", "), if bad.len() > 3 { format!(", ... and {} more", bad.len() - 3) } else { String::new() })
        + &if blind == 0 { String::new() } else if blind == bad.len() { format!("; {} could not be looked at, so nobody knows whether {} good", if blind == 1 { "it" } else { "they" }, if blind == 1 { "it is" } else { "they are" }) } else { format!("; {blind} of them could not be looked at") });
    Err(match (first, bad.iter().find_map(|b| b.4.as_ref().filter(|_| !b.3))) { (Some(b), _) => e.fix(format!("what is wrong, and what can be saved: glass verify {}", shell(&b.2))), (None, Some(f)) => e.fix(f.clone()), _ => e })
}

fn info(archive: &Path, a: &Archive, json: bool) -> Result<()> {
    let ix = &a.index; let (unused, spare) = change::spare(ix, &|_| false);
    #[derive(Default, Clone, Copy)] struct Sum { files: u64, bytes: u64, stored: u64, packed: u64 }
    let mut kinds: std::collections::BTreeMap<&str, Sum> = Default::default(); let mut all = Sum::default(); let (mut dirs, mut links) = (0, 0);
    for e in &ix.entries { match e.kind { Kind::File(c) => for s in [kinds.entry(c.name()).or_default(), &mut all] { s.files += 1; s.bytes += e.size }, Kind::Dir => dirs += 1, Kind::Link => links += 1 } }
    for b in &ix.blocks { for s in [kinds.entry(b.class.name()).or_default(), &mut all] { s.stored += b.raw as u64; s.packed += b.len as u64 } }
    // the backends, the one with most of the content first: blocks, content, packed
    let mut by: Vec<(&str, u64, u64, u64)> = ix.backends.iter().map(|b| (&b.name[..], 0, 0, 0)).collect(); for b in &ix.blocks { let s = &mut by[b.backend as usize]; s.1 += 1; s.2 += b.raw as u64; s.3 += b.len as u64 } let main = by[ix.main() as usize].0; by.sort_by_key(|b| (std::cmp::Reverse(b.2), b.0 != main));
    let mut o = vec![]; let ratio = |a: u64, b: u64| if b == 0 { 0. } else { a as f64 / b as f64 }; let index = a.size.checked_sub(all.packed).ok_or_else(|| corrupt("sizes of blocks"))?;
    if json {
        let mut j = Obj::new(&mut o); j.str("archive", bytes(archive)).str("backend", main.as_bytes()).num("files", all.files).num("folders", dirs).num("links", links).num("bytes", all.bytes).num("repeated", all.bytes.saturating_sub(all.stored)).num("packed", a.size).num("index", index).num("blocks", ix.blocks.len() as u64).num("unused", unused).num("spare", spare);
        let k = j.key(b"backends"); k.push(b'['); for (i, b) in by.iter().enumerate() { if i > 0 { k.push(b',') } let mut j = Obj::new(k); j.str("backend", b.0.as_bytes()).num("blocks", b.1).num("bytes", b.2).num("packed", b.3); j.end() } k.push(b']');
        let k = j.key(b"kinds"); k.push(b'['); for (i, (n, s)) in kinds.iter().enumerate() { if i > 0 { k.push(b',') } let mut j = Obj::new(k); j.str("kind", n.as_bytes()).num("files", s.files).num("bytes", s.bytes).num("repeated", s.bytes.saturating_sub(s.stored)).num("packed", s.packed); j.end() } k.push(b']'); j.line();
    } else {
        writeln!(o, "{}: {}, {}, {}; {} -> {} ({:.2}x), {}", archive.display(), count(all.files as u64, "file"), count(dirs as u64, "folder"), count(links as u64, "link"), show(all.bytes), show(a.size), ratio(all.bytes, a.size),
            if by.len() == 1 { format!("backend {}", main.escape_debug()) } else { format!("backends {}", by.iter().map(|b| format!("{} {:.0}%", b.0.escape_debug(), ratio(b.2, all.stored) * 100.)).collect::<Vec<_>>().join(", ")) })?;
        let tty = screen::on(1); if tty { o = screen::fold(std::str::from_utf8(&o).unwrap_or_default().trim_end(), screen::columns(1), 2).into_bytes(); o.extend(b"\n\n") }
        let head = ["kind", "files", "size", "repeated", "packed", "ratio"]; let mut rows: Vec<Vec<String>> = kinds.iter().map(|(n, s)| vec![n.to_string(), s.files.to_string(), show(s.bytes), format!("{:.0}%", ratio(s.bytes.saturating_sub(s.stored), s.bytes) * 100.), show(s.packed), format!("{:.2}", ratio(s.bytes, s.packed))]).collect();
        rows.push(vec!["index".into(), String::new(), String::new(), String::new(), show(index)]);
        if tty { let mut t = Table::new(None, head.len() - 1); t.start(head.iter().map(|n| n.as_bytes()), b',', &mut o); for r in rows { t.cells(r.into_iter().map(|c| c.into()).collect(), &mut o) } t.end(&mut o) }
        else { for r in std::iter::once(head.map(String::from).to_vec()).chain(rows) { let r: Vec<String> = r.iter().zip([8, 8, 8, 9, 8, 7]).enumerate().map(|(i, (c, w))| if i == 0 { format!("{c:w$}") } else { format!("{c:>w$}") }).collect(); writeln!(o, "{}", r.join(" "))? } }
        if tty && (unused > 0 || spare > a.size / 50) { o.push(b'\n') }
        if unused > 0 { writeln!(o, "{} of the contents belong to files that were removed or replaced since", show(unused))? }
        if unused > 0 || spare > a.size / 50 { writeln!(o, "about {} of the archive is not used; to give it back: glass compact {}", show(spare), on_disk(archive))? }
    }
    Ok(screen::stdout().lock().write_all(&o)?)
}
/// What a name that is not in the archive may have been meant to be.
fn suggest(a: &Archive, typed: &str, archive: &Path) -> (String, Option<Run>) {
    let p = typed.trim_start_matches("./").trim_matches('/'); let paths = || a.index.entries.iter().map(|e| a.index.path(e)); let list = || (format!("see the names with: glass ls {}", shell(archive)), None);
    if let Some(f) = p.strip_prefix(&format!("{}:", archive.display())) { return (format!("the archive is named only once, with the files after it: {} {}", shell(archive), shell(Path::new(f))), None) }
    if p.is_empty() || p.contains(['*', '?', '[', '{']) { return list() }
    let mean = |v: &[&[u8]]| { let v: Vec<_> = v.iter().map(|q| String::from_utf8_lossy(q).into_owned()).collect(); (format!("did you mean {}?", v.join(" or ")), (v.len() == 1 && (!p.contains(',') || v[0].contains(','))).then(|| Run::Swap(typed.into(), if v[0].starts_with('-') { format!("./{}", v[0]) } else { v[0].clone() }.into()))) };
    let parts: Vec<&str> = p.split(',').collect(); if parts.len() > 1 && parts.iter().all(|x| a.find(x.trim().as_bytes()).is_some()) { return (format!("names stand apart, without a comma: {}", parts.iter().map(|x| on_disk(Path::new(x.trim()))).collect::<Vec<_>>().join(" ")), None) }
    // with folders in front that are not in the archive, such as the packed folder itself; or without the folders it is in
    let mut tail = Some(p); while let Some(t) = tail { if paths().any(|q| q == t.as_bytes()) { return mean(&[t.as_bytes()]) } tail = t.split_once('/').map(|x| x.1) }
    let (folder, name) = p.rsplit_once('/').unwrap_or(("", p)); let last = |q: &[u8]| q.rsplit(|&c| c == b'/').next().unwrap_or(q).to_vec();
    let names: std::collections::BTreeSet<String> = paths().filter_map(|q| String::from_utf8(last(q)).ok()).collect();
    let Some(near) = names.get(name).map(|n| &n[..]).or_else(|| closest(name, names.iter().map(|n| n.as_str()))) else { return list() };
    // several files can have that name: the one in the folder that was typed, or else those with the fewest folders before them
    let mut v: Vec<&[u8]> = paths().filter(|q| last(q) == near.as_bytes()).collect(); let of = |q: &[u8]| q[..q.len() - near.len()].strip_suffix(b"/").unwrap_or(b"") == folder.as_bytes();
    if let Some(&q) = v.iter().find(|q| of(q)) { return mean(&[q]) } let depth = |q: &[u8]| memchr::memchr_iter(b'/', q).count(); let least = v.iter().map(|q| depth(q)).min(); v.retain(|q| Some(depth(q)) == least); v.sort_unstable(); v.truncate(3); mean(&v)
}

fn failed(e: &Error, json: bool) -> ExitCode {
    let advice = e.fix.as_deref().map(|f| if e.code == "where" { f.into() } else { os::typed_here(f) }); // there quotes are those inside of a condition
    let run = e.run.as_ref().and_then(command);
    if json { let mut b = vec![]; let mut j = Obj::new(&mut b); j.str("error", e.code.as_bytes()).str("message", e.msg.as_bytes()); if let Some(f) = &advice { j.str("fix", f.as_bytes()); } if let Some(r) = &run { j.str("run", r.as_bytes()); } j.line(); let _ = std::io::stderr().write_all(&b); } 
    else { screen::error(e.code, &e.msg, advice.as_deref(), run.as_deref().filter(|r| !e.fix.as_ref().is_some_and(|f| f.contains(r)))) }
    ExitCode::from(2)
}
/// Help, with its commands as they are typed on this system.
fn page(s: &str, styled: &str, fd: i32) -> std::io::Result<()> { screen::page(&os::typed_here(s), &os::typed_here(styled), fd) }
/// All examples, a part for each command; `tests/first_group.rs` runs every one.
const EXAMPLES: &str = include_str!("examples.txt");
fn section(name: &str) -> Option<&'static str> { EXAMPLES.split("== ").find_map(|s| s.split_once('\n').filter(|x| x.0 == name).map(|x| x.1)) }
/// The examples of a command, or without a name the first one of each.
fn examples(verb: &str) -> Option<String> {
    let c = <Cli as clap::CommandFactory>::command();
    if !verb.is_empty() { let n = c.find_subcommand(verb)?.get_name(); return Some(format!("{}\nAll options: glass help {n}\n", section(n)?)) }
    let first = |n: &str| section(n).and_then(|s| s.lines().find_map(|l| l.strip_prefix(&format!("  glass {n} ")))).and_then(|l| l.split_once("   ")).map(|(a, b)| format!("  {:<50}  {}\n", format!("glass {n} {a}"), b.trim_start())); let mut t: String = c.get_subcommands().filter_map(|s| first(s.get_name())).collect();
    t += "\nMore of one command: glass grep --examples. All its options: glass help grep. For AI agents: glass help agents\n"; Some(t)
}
/// The commands, with a word on the examples at the end of the help of each.
fn commands() -> clap::Command {
    <Cli as clap::CommandFactory>::command().mut_subcommands(|s| if section(s.get_name()).is_none() { s } else { let more = format!("Examples to copy: glass {} --examples", s.get_name()); let t = s.get_after_help().map_or(more.clone(), |h| format!("{h}\n\n{more}")); s.after_help(t) })
}
/// `head -5` and `tail -5` stand for `-n5`, but not where an option waits for its value.
fn short(mut v: Vec<OsString>) -> Vec<OsString> {
    let end = v.iter().position(|a| a == "--").unwrap_or(v.len()); let Some(c) = v[..end].iter().skip(1).position(|a| !a.as_encoded_bytes().starts_with(b"-")).map(|i| i + 1).filter(|&i| v[i] == "head" || v[i] == "tail") else { return v };
    for i in c + 1..end { let n = v[i].as_encoded_bytes(); if n.len() > 1 && n[0] == b'-' && n[1..].iter().all(u8::is_ascii_digit) && !["-n", "--lines", "-j", "--threads", "--memory"].iter().any(|o| v[i - 1] == *o) { v[i] = os::word(&[b"-n", &n[1..]].concat()).to_owned() } } v
}
/// The words after `glass`.
fn typed() -> Vec<OsString> { std::env::args_os().skip(1).collect() }
/// The command that an error proposes, ready for a shell. None, if the parser does not take it, or if it would remove, replace or delete something: that is for the user to type.
fn command(r: &Run) -> Option<String> {
    let v = match r { Run::Words(v) => v.clone(), Run::Swap(x, y) => {
        let (mut n, join) = (0, |a: &[u8], b: &[u8]| os::word(&[a, b].concat()).to_owned());
        let v = typed().into_iter().map(|a| { let (b, x) = (a.as_encoded_bytes(), x.as_encoded_bytes()); // alone, before a = or, as in A.glass:FILE, after a colon
            let new = if b == x { y.clone() } else if let Some(r) = b.strip_prefix(x).filter(|r| x.starts_with(b"--") && r.starts_with(b"=")) { join(y.as_encoded_bytes(), r) } else if let Some(h) = b.strip_suffix(x).filter(|h| h.ends_with(b".glass:")) { join(h, y.as_encoded_bytes()) } else { return a };
            n += 1; new }).collect(); if n != 1 { return None } v } };
    match <Cli as Parser>::try_parse_from(short(std::iter::once("glass".into()).chain(v.iter().cloned()).collect())).ok()?.cmd {
        Cmd::Rm { .. } | Cmd::Pack { force: true, .. } | Cmd::Pack { delete_originals: true, .. } | Cmd::Add { force: true, .. } | Cmd::Add { delete_originals: true, .. } | Cmd::Merge { force: true, .. } => return None, _ => {} }
    let word = |a: &OsString| { let a = a.to_str().filter(|a| !a.contains(glasspack::util::harmful))?; let q = shell(Path::new(a)); Some(if q.len() == a.len() + 2 && a.starts_with('-') && { let b = a.trim_start_matches('-'); b.is_empty() || shell(Path::new(b)) == b } { a.into() } else { q }) };
    Some(format!("glass {}", v.iter().map(word).collect::<Option<Vec<String>>>()?.join(" ")))
}
/// The archive and the names after it, of the commands that are written so.
fn places(c: &Cmd) -> Option<(&'static str, PathBuf, Vec<OsString>)> {
    let own = |v: &[PathBuf]| v.iter().map(|p| p.clone().into()).collect(); Some(match c {
        Cmd::Cat { archive, paths, .. } | Cmd::Head { archive, paths, .. } | Cmd::Tail { archive, paths, .. } | Cmd::Slice { archive, paths, .. } | Cmd::Wc { archive, paths, .. } | Cmd::Rm { archive, paths, .. } => ("", archive.clone(), paths.clone()),
        Cmd::Grep { archive, globs, .. } => ("grep", archive.clone(), globs.clone()), Cmd::Unpack { archive, globs, output: None, .. } => ("unpack", archive.clone(), globs.clone()),
        Cmd::Ls { archive, globs, .. } | Cmd::Query { archive, globs, .. } | Cmd::Schema { archive, globs, .. } | Cmd::Unpack { archive, globs, .. } => ("", archive.clone(), globs.clone()),
        Cmd::Add { archive, paths, .. } => ("add", archive.clone(), own(paths)), _ => return None })
}
/// Better advice for what only the whole command tells: names in the wrong order, an archive that is still to be made, a folder to unpack into.
fn advise(e: Error, verb: &str, archive: &Path, paths: &[OsString]) -> Error {
    let t = typed(); let at = |x: &std::ffi::OsStr| t.iter().position(|a| a == x); let ends = |p: &std::ffi::OsStr| p.as_encoded_bytes().ends_with(b".glass"); let gone = e.code == "io" && std::fs::symlink_metadata(archive).is_err();
    if gone || e.code == "not-glass" {
        if let (false, Some(p)) = (ends(archive.as_os_str()), paths.iter().find(|p| ends(p) && Path::new(p).is_file())) { if let (Some(i), Some(j)) = (at(archive.as_os_str()), at(p)) {
            let mut v = t.clone(); let word = archive.to_str().unwrap_or("*");
            if verb == "grep" && i > 1 && i < j && t[i - 1..j].iter().all(|a| !a.as_encoded_bytes().starts_with(b"-")) && !Archive::open(Path::new(p), 256 << 20).is_ok_and(|a| a.find(word.as_bytes()).is_some() || word.contains(['*', '/'])) {
                let whole = t[i - 1..j].join(std::ffi::OsStr::new(" ")); v.splice(i - 1..j, [whole]); return e.fix("a pattern with spaces in it needs quotes").run(Run::Words(v))
            }
            if i < j { let a = v.remove(j); v.insert(i, a) } let run = Run::Words(v); let c = command(&run).filter(|_| t[0] != "--json").map_or(String::new(), |c| format!(": {c}")); return e.fix(format!("the archive comes first{c}")).run(run)
        } }
        if gone && verb == "add" {
            let new: Vec<_> = [&["pack".into()], paths, &["-o".into(), archive.into()]].concat(); let near = e.fix.as_ref().filter(|f| f.starts_with("did you mean")).cloned();
            return match near { Some(f) => e.fix(format!("{f} To make a new archive: glass pack PATH -o NAME.glass")).run(None), None => { let whole = t.len() == paths.len() + 2; e.fix("add puts files into an archive that is there; to make one: glass pack PATH -o NAME.glass").run(whole.then_some(Run::Words(new))) } }
        }
    }
    if let (Some(g), "no-match", "unpack", true) = (paths.last(), e.code, verb, e.fix.as_ref().is_some_and(|f| !f.starts_with("did you mean"))) {
        let b = g.as_encoded_bytes(); if e.msg.contains(&format!("'{}'", g.to_string_lossy())) && (b.last().is_some_and(|&c| os::between(c)) || Path::new(g).is_dir()) { if let Some(i) = at(g) {
            let mut v = t; let mut to = v.remove(i); if b.len() > 1 && os::between(b[b.len() - 1]) { to = os::word(&b[..b.len() - 1]).to_owned() } v.extend(["-o".into(), to]); return e.fix("a folder to unpack into belongs to -o").run(Run::Words(v))
        } }
    }
    e
}
/// Arguments that do not fit, in the same form as every other error, with what people coming from other tools need.
fn usage(e: &clap::Error) -> Error {
    use clap::error::{ContextKind, ContextValue};
    let get = |k| match e.get(k) { Some(ContextValue::String(s)) => Some(s.clone()), Some(ContextValue::Strings(v)) => v.first().cloned(), _ => None };
    let all = e.render().to_string(); let msg = all.trim_start_matches("error: ").split("\n\n").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let (verb, arg) = (std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).find(|a| !a.starts_with('-')).unwrap_or_default(), get(ContextKind::InvalidArg).unwrap_or_default()); let arg = arg.split(['=', ' ']).next().unwrap_or("");
    let verb = if <Cli as clap::CommandFactory>::command().find_subcommand(&verb).is_some() { verb } else { String::new() }; // `glass -tf logs.glass`
    let sub = get(ContextKind::InvalidSubcommand).unwrap_or_default(); let here = shell(Path::new(&sub));
    let habit = match (&verb[..], arg) {
        ("pack", "--replace") => "to delete the originals once every file has been compared with the archive: --delete-originals; to overwrite an existing archive: --force",
        ("add" | "append", "--replace") => "to put files that changed in the place of the version in the archive: --force; to delete the originals afterwards: --delete-originals",
        ("pack" | "add" | "append", "--delete" | "--remove-files" | "--move") => "--delete-originals deletes the originals, once every file has been compared with the archive",
        ("head" | "tail", "-c" | "--bytes") => "it takes lines; for bytes: glass cat ARCHIVE FILE | head -c 100", ("tail", "-f" | "-F" | "--follow") => "a file in an archive does not grow",
        ("wc", "-w" | "-c" | "-m") => "it prints lines, words and bytes; -l only the lines, --fast lines and bytes without unpacking",
        ("rm", "-r" | "-R" | "--recursive" | "-rf" | "-f" | "--force") => "the name of a folder always takes everything in it, and nothing is asked: leave it out",
        ("compact", "--backend" | "--fast" | "--small") => "every block keeps the level it was packed with; for another one: glass unpack ARCHIVE, then glass pack FOLDER --small",
        ("pack" | "add" | "append", "-9" | "--best" | "--max" | "--ultra" | "--smallest" | "-z") => "--small gives the smallest archive", ("pack" | "add" | "append", "-1" | "--fastest" | "--quick") => "--fast packs fastest",
        ("pack" | "add" | "append", "--level" | "-l") => "the levels are --fast, nothing, and --small", ("compact", "-f" | "--force" | "--in-place") => "without -o the archive itself becomes smaller",
        ("merge", "--at") => "--prefix FOLDER, once for each archive", ("merge", "--backend" | "--fast" | "--small") => "it copies blocks as they are; an archive can hold blocks of several backends",
        ("query", "--distinct" | "--unique") => "--count-by COLUMNS lists the different values", ("query", "--desc" | "--reverse" | "-r") => "the direction belongs to --sort: --sort 'ms desc'",
        ("query", "--min" | "--max" | "--median") => "P0 is the smallest value, P50 the median, P100 the largest: --percentile 'ms P0 P50 P100'", ("query", "--sum") => "it has --avg, --std and --percentile; for a sum pipe the numbers into awk or DuckDB: glass query ARCHIVE '*.csv' --select ms",
        ("query" | "cat" | "head" | "tail" | "slice" | "wc" | "ls" | "schema", "-o" | "--output") => "it prints to stdout: add > FILE",
        ("query" | "grep", "-n" | "--top" | "--head" | "--first") => "-m N (--limit N) gives the first N", ("unpack", "-f" | "--force" | "--overwrite") => "it never overwrites a file: move or delete the old one first, or unpack into another folder with -o",
        ("cat", "-n" | "--head" | "--tail") => "glass head and glass tail give the first and last lines, --lines 100:200 those between",
        ("grep", "--max-count") => "-m N (--limit N) stops after N results of all files together", ("pack" | "add" | "append", "--ignore") => "--exclude PATTERN leaves files out",
        ("grep", "-e" | "--regexp") => "the pattern stands by itself: glass grep PATTERN ARCHIVE",
        ("grep", "-o" | "--only-matching") => "it prints whole lines; for the matching parts alone: glass cat ARCHIVE '*' | grep -o PATTERN",
        ("", "-t" | "--list") => "the names in an archive: glass ls ARCHIVE", ("", "-x" | "--extract") => "glass unpack ARCHIVE", ("", "-c" | "--create") => "to make an archive: glass pack FOLDER",
        ("ls", "-d" | "--depth") => "for the top level: glass ls ARCHIVE | cut -d/ -f1 | sort -u",
        _ => match &sub[..] {
            "" => "",
            "more" | "less" | "view" | "show" | "print" | "get" | "open" | "read" => "to print a file: glass cat ARCHIVE FILE; to see the names: glass ls ARCHIVE", "version" => "glass --version",
            "create" | "c" | "compress" => "to make an archive: glass pack FOLDER",
            "l" | "dir" | "names" => "the names in an archive: glass ls ARCHIVE", "restore" | "recover" | "decompress" | "uncompress" | "expand" | "untar" | "unzip" => "to bring the files back: glass unpack ARCHIVE",
            "rename" | "mv" | "move" => "names in an archive cannot be changed; glass unpack ARCHIVE brings the files back, to be packed again under other names", "replace" => "to put files that changed in the place of the version in the archive: glass add ARCHIVE PATH --force",
            "update" | "sync" => "to add what is new or changed: glass add ARCHIVE FOLDER/. --force",
            "sed" | "lines" | "range" => "a range of lines: glass slice ARCHIVE FILE -L 100:200", "count" => "glass wc ARCHIVE counts lines, words and bytes; glass grep -c PATTERN ARCHIVE lines that match",
            "delete" | "del" | "erase" => "glass rm ARCHIVE NAME... takes files out of an archive", "vacuum" | "gc" | "shrink" | "repack" | "optimize" => "glass compact ARCHIVE gives back what is not used", "join" | "concat" | "combine" => "glass merge A.glass B.glass -o C.glass",
            "stats" | "stat" | "du" | "size" => "sizes: glass info ARCHIVE", "test" | "check" | "t" => "glass verify ARCHIVE", "diff" | "compare" | "status" => "to compare an archive with its folder: glass verify ARCHIVE FOLDER", "sql" | "select" | "filter" => "glass query ARCHIVE '*.csv' --where 'ms > 100' --select host,ms",
            _ if sub.ends_with(".glass") || sub.contains(".glass:") => return Error::new("usage", msg).fix(format!("the command comes first, e.g. glass ls {here}")),
            _ if Path::new(&sub).is_dir() => return Error::new("usage", msg).fix(format!("the command comes first: glass pack {here}")), _ => "",
        } };
    if e.kind() == clap::error::ErrorKind::ArgumentConflict { return Error::new("usage", msg).fix("leave one of the two out") }
    if verb == "slice" && typed().len() > 1 && (e.kind() == clap::error::ErrorKind::MissingRequiredArgument || e.kind() == clap::error::ErrorKind::UnknownArgument && arg.trim_start_matches('-').starts_with(|c: char| c.is_ascii_digit())) { // the range stands among the names
        let t = typed(); let is = |a: &OsString| a.to_str().is_some_and(|a| a.contains(|c: char| c.is_ascii_digit()) && a.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | '-' | ',' | '.')) && !Path::new(a).exists()); let at = t.iter().skip(1).position(is).map(|i| i + 1);
        let r = Error::new("usage", "slice needs the lines that you want"); let Some(i) = at else { return r.fix("add -L and which, e.g. -L 1:20, or -L -20 for the last 20") };
        let mut v = t.clone(); let s = v.remove(i); let s = s.to_string_lossy(); let s = match line_range(&s, u64::MAX >> 2) { Err(Error { run: Some(Run::Swap(_, y)), .. }) => y, Err(_) => return r.fix("add -L and which, e.g. -L 1:20, or -L -20 for the last 20"), Ok(_) => s.into_owned().into() }; v.extend(["-L".into(), s.clone()]);
        return r.fix(format!("the range needs -L: -L {}", s.display())).run(Run::Words(v))
    }
    if let Some(f) = dash(&verb, e) { return Error::new("usage", msg).fix(f) }
    // what clap proposes shares some letters and may do something else altogether: `more` is not `remove`
    let c = <Cli as clap::CommandFactory>::command(); let names: Vec<String> = match (e.kind(), c.find_subcommand(&verb)) {
        (clap::error::ErrorKind::InvalidSubcommand, _) => c.get_subcommands().flat_map(|s| std::iter::once(s.get_name()).chain(s.get_all_aliases())).filter(|n| !matches!(*n, "rm" | "remove") || sub.starts_with("rem")).map(|n| n.into()).collect(),
        (clap::error::ErrorKind::UnknownArgument, Some(s)) if arg.starts_with("--") => s.get_arguments().filter(|a| !a.is_hide_set()).filter_map(|a| a.get_long()).chain(["json", "help", "examples"]).map(|n| format!("--{n}")).collect(), _ => vec![] };
    let bad = if sub.is_empty() { arg } else { &sub }; let whole: Vec<&String> = names.iter().filter(|n| bad.len() > 4 && n.starts_with(bad)).collect(); let to_print = matches!(bad, "more" | "less" | "view" | "show" | "print" | "get" | "open" | "read"); let near = if to_print || !habit.is_empty() { None } else if let [n] = whole[..] { Some(&n[..]) } else { closest(bad, names.iter().map(|n| n.as_str())) };
    let swap = near.or(match (&verb[..], bad) { ("grep", "--max-count") | ("grep" | "query", "-n" | "--top" | "--head" | "--first") => Some("--limit"), ("pack" | "add" | "append", "--ignore") => Some("--exclude"),
        _ if to_print => Some(if typed().iter().filter(|a| !a.as_encoded_bytes().starts_with(b"-")).count() > 2 { "cat" } else { "ls" }), _ => None }).map(|n| Run::Swap(bad.into(), n.into()));
    let longer = names.iter().filter(|n| n.len() > 5 && bad.starts_with(n.as_str())).max_by_key(|n| n.len()); let like = near.or(longer.map(|n| &n[..])).map(|s| format!("did you mean {s}?"));
    let own = if e.kind() == clap::error::ErrorKind::UnknownArgument && near.is_none() { c.find_subcommand(&verb).map(|s| s.clone().bin_name(format!("glass {verb}")).render_usage().to_string()) } else { None }; // that of clap names what it takes for near
    let line = own.as_deref().unwrap_or(&all).lines().find_map(|l| l.strip_prefix("Usage: ")).map(|l| format!("{l}   (glass help{} shows more)", if sub.is_empty() && !verb.is_empty() { format!(" {verb}") } else { String::new() }));
    let r = Error::new("usage", msg); if !habit.is_empty() { return r.fix(habit).run(swap) }
    match like.or(line).or_else(|| Some(format!("see: glass help {verb}"))) { Some(f) => r.fix(f).run(swap), None => r }
}

/// A value that begins with `-` was taken for an option: how to write it.
fn dash(verb: &str, e: &clap::Error) -> Option<String> {
    if e.kind() != clap::error::ErrorKind::UnknownArgument { return None }
    let a: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect(); let quoted = |s: &str| shell(Path::new(s)).trim_start_matches("./").to_string();
    for w in a.windows(2) { let o = match &w[0][..] { "--where" | "-w" => "where", "--select" | "-s" => "select", "--parse" | "-p" => "parse", "--count-by" => "count-by", _ => continue }; if verb == "query" && w[1].starts_with('-') && !w[1].starts_with("--") { return Some(format!("a value that begins with - is written with =, e.g. --{o}={}", if w[1].contains([' ', '<', '>']) { quoted(&w[1]) } else { w[1].clone() })) } }
    let p = a.iter().position(|x| x == "grep")? + 1; let (x, rest) = (a.get(p)?, a.get(p + 1)?); if x.starts_with('-') && x.contains([' ', '>', '<', '[', '|']) { return Some(format!("a pattern that begins with - comes after --: glass grep -- {} {}", quoted(x), quoted(rest))) } None
}

fn threads(s: &str) -> std::result::Result<usize, String> { match s.parse() { Ok(0) | Err(_) => Err("it takes a number from 1".into()), Ok(n) => Ok(n) } }
fn width(s: &str) -> std::result::Result<usize, String> { match s.parse() { Ok(n) if n >= 40 => Ok(n), Ok(_) => Err("a line is shown with at least 40 bytes".into()), Err(_) => Err("not a number of bytes".into()) } }

/// Options that count for nothing beside another one: the command, that one, those, and why. What was typed is refused rather than ignored; a default or a setting is not typed.
const IDLE: &[(&str, &str, &[&str], &str)] = &[
    ("grep", "count", &["limit", "skip", "width"], "it counts every line that matches and prints none"),
    ("grep", "files", &["width", "bare"], "it prints names of files and no lines"),
    ("query", "count", &["limit", "skip"], "it counts every row"),
    ("query", "parse", &["header"], "it reads every file as lines of text"),
    ("help", "command", &["all"], "it shows all of that one command"),
];
fn idle(c: &clap::Command, m: &clap::ArgMatches) -> Result<()> {
    let Some((n, s)) = m.subcommand() else { return Ok(()) }; let c = c.find_subcommand(n).unwrap();
    let typed = |x: &str| s.try_contains_id(x).unwrap_or(false) && s.value_source(x) == Some(clap::parser::ValueSource::CommandLine);
    let name = |x: &str| { let a = c.get_arguments().find(|a| a.get_id() == x).unwrap(); match (a.get_short(), a.get_long()) { (Some(s), Some(l)) => format!("--{l} (-{s})"), (_, Some(l)) => format!("--{l}"), _ => "the name of a command".into() } };
    let no = |x: &str, y: &str, why: &str| Err(Error::new("usage", format!("{} has no effect together with {y}: {why}", name(x))).fix("leave one of the two out"));
    for (cmd, with, those, why) in IDLE { if *cmd == n && typed(with) { if let Some(x) = those.iter().find(|x| typed(x)) { return no(x, &name(with), why) } } }
    if n == "grep" && ["context", "after_context", "before_context"].iter().all(|x| typed(x)) { return no("context", "--after-context (-A) and --before-context (-B)", "these two say it all").map_err(|e: Error| e.fix("leave --context out")) }
    Ok(())
}

glasspack::at_start!();
fn main() -> ExitCode { os::run(all) }
fn all() -> ExitCode {
    let t = typed(); let mut before = t.iter().take_while(|a| *a != "--").map(|a| a.to_string_lossy()).peekable(); while let Some(a) = before.next() { if a == "--json" || matches!(&a[..], "--format=csv" | "--format=jsonl") || a == "--format" && before.peek().is_some_and(|f| f == "csv" || f == "jsonl") { screen::plain() } }
    let c = answer(); screen::end(); c
}
fn answer() -> ExitCode {
    os::begin();
    let t = typed(); let end = t.iter().position(|a| a == "--").unwrap_or(t.len()); let name = || t[..end].iter().find(|a| !a.as_encoded_bytes().starts_with(b"-") && *a != "help").map_or("".into(), |a| a.to_string_lossy());
    if t[..end].iter().any(|a| a == "--examples") || t.len() == 1 && t[0] == "examples" { if let Some(x) = examples(&name().replace("examples", "")) { return match page(&x, &x, 1) { Ok(()) => ExitCode::SUCCESS, Err(e) => failed(&e.into(), false) } } }
    let mut c = commands(); let m = c.try_get_matches_from_mut(short(os::arguments()));
    let cli = match m.and_then(|m| { let x = <Cli as clap::FromArgMatches>::from_arg_matches(&m)?; Ok((x, idle(&c, &m))) }) { Ok((c, Ok(()))) => c, Ok((c, Err(e))) => return failed(&e, c.json), Err(e) => { if !e.use_stderr() || e.kind() == clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand { let fd = if e.use_stderr() { 2 } else { 1 }; let t = e.render(); if !screen::on(fd) && matches!(os::typed_here(&t.to_string()), std::borrow::Cow::Borrowed(_)) { e.exit() } let _ = page(&t.to_string(), &t.ansi().to_string(), fd); return ExitCode::from(e.exit_code() as u8) }
        return failed(&usage(&e), std::env::args_os().skip(1).take_while(|a| a != "--").any(|a| a == "--json")) } }; let json = cli.json;
    let places = places(&cli.cmd); let r = run(cli).map_err(|e| match &places { Some((c, a, p)) => advise(e, c, a, p), None => e }); if std::env::var_os("GLASS_STATS").is_some() { eprintln!("peak {}", os::peak()) }
    match r {
        Ok(c) => ExitCode::from(c),
        Err(e) => failed(&e, json),
    }
}
