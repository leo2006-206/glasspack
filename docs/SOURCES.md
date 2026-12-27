# Sources

What glasspack is built from and on. The program was called tfs while it was made.
A source listed under "looked at" was read or measured, not used. "Not read" means: known to us only from an abstract, a summary or another source.

## 1. Code inside glasspack
The program contains these libraries. Their full licence texts are in `THIRD-PARTY-LICENSES.md`.

| Library | For | Licence |
|---|---|---|
| [Zstandard](https://github.com/facebook/zstd) 1.6.0, through [zstd-rs](https://github.com/gyscos/zstd-rs) (`zstd`, `zstd-safe`, `zstd-sys`) | the usual compressor | BSD-3-Clause; `zstd-sys` also BSD-2-Clause |
| [XZ Utils](https://tukaani.org/xz/), liblzma 5.2, through [xz2-rs](https://github.com/alexcrichton/xz2-rs) (`lzma-sys`) | xz | public domain; the wrapper MIT or Apache-2.0 |
| [lz4_flex](https://github.com/pseitz/lz4_flex) | lz4 | MIT |
| [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) with `arrayvec`, `constant_time_eq`, `cpufeatures`, `cfg-if` | finding equal content | CC0-1.0 or Apache-2.0; the helpers alike or MIT |
| [xxhash-rust](https://github.com/DoumanAsh/xxhash-rust), after [xxHash](https://github.com/Cyan4973/xxHash) | checksums | BSL-1.0 |
| [crc32fast](https://github.com/srijs/rust-crc32fast) | checksums | MIT or Apache-2.0 |
| [regex](https://github.com/rust-lang/regex) (`regex-automata`, `regex-syntax`), [memchr](https://github.com/BurntSushi/memchr), [aho-corasick](https://github.com/BurntSushi/aho-corasick), [bstr](https://github.com/BurntSushi/bstr), [globset](https://github.com/BurntSushi/ripgrep/tree/master/crates/globset) | search and patterns | MIT, with Apache-2.0 or the Unlicense as the other choice |
| [clap](https://github.com/clap-rs/clap) with the [anstyle](https://github.com/rust-cli/anstyle) family, `strsim`, `utf8parse`, `is_terminal_polyfill`, `heck` | the command line | MIT, most also Apache-2.0 |
| [toml](https://github.com/toml-rs/toml) with `serde_core`, `serde_spanned`, `winnow` | settings | MIT, most also Apache-2.0 |
| [libsais](https://github.com/IlyaGrebnov/libsais) 2.10.4 (Ilya Grebnov), through [`libsais-sys`](https://docs.rs/crate/libsais-sys/0.2.0) 0.2.0 (Felix Leander Droop) | sorting for `--small`, only when packing | Apache-2.0; the wrapper MIT or Apache-2.0 |
| [libc](https://github.com/rust-lang/libc), [log](https://github.com/rust-lang/log) | the system | MIT or Apache-2.0 |

Exact versions: `Cargo.lock`. It also names packages needed only to build (`cc`, `syn`, `quote`, `unicode-ident` with the Unicode-3.0 licence, and others) or only on Windows; none asks for more than its notice.
The Python module uses Python's standard library alone; pandas and pyarrow only if the user has them.

## 2. Ideas glasspack builds on
| Source | What we took |
|---|---|
| **OpenZL**: Collet et al., [A Graph-Based Model for Compression](https://arxiv.org/abs/2510.03203), 2025; [Using Graphs to Compress Smaller and Faster](https://arxiv.org/abs/2605.09928), 2026 | each block records how it was made, and one reader handles every recipe |
| **BtrBlocks**: [Efficient Columnar Compression for Data Lakes](https://www.cs.cit.tum.de/fileadmin/w00cfj/dis/papers/btrblocks.pdf), SIGMOD 2023; [the same in Vortex](https://vortex.dev/blog/btrblocks-compressor) | try a sample, spread over the data, before choosing a form |
| **DeLog**: Yu et al., [An Efficient Log Compression Framework with Pattern Signature Synthesis](https://arxiv.org/abs/2601.15084), 2026 | a simple splitter of lines by their digits, no mining of log templates |
| **CLP**: Rodrigues et al., [Efficient and Scalable Search on Compressed Text Logs](https://www.usenix.org/conference/osdi21/presentation/rodrigues), OSDI 2021 | search the fixed text and the values first, rebuild lines only where a match may run over an edge |
| **LogGrep**: Wei et al., [Fast and Cheap Cloud Log Storage](https://yangwang83.github.io/papers/eurosys23-final39.pdf), EuroSys 2023 | a small summary for each column, so that search can skip it |
| **μSlope**: Wang et al., [High Compression and Fast Search on Semi-Structured Logs](https://www.usenix.org/conference/osdi24/presentation/wang-rui), OSDI 2024 | it confirmed our shape number for each line, which keeps the order of records |
| **Corra**: Liu et al., [Correlation-Aware Column Compression](https://arxiv.org/abs/2403.17229), 2024 | storing a column by what is left after other columns; ours takes up to three, with powers of ten |
| Howard Hinnant, [chrono-Compatible Low-Level Date Algorithms](https://howardhinnant.github.io/date_algorithms.html) | days to dates and back, for the one clock of a block |
| **Content-defined cutting** with a gear hash, a widely known method | finding repeats across the whole archive. We did not note where we learned it; FastCDC (USENIX ATC 2016) is a well-known one |
| [ripgrep](https://github.com/BurntSushi/ripgrep), [DuckDB](https://duckdb.org/) | how search and queries should answer; both also check our answers |
| [Zip Slip](https://security.snyk.io/research/zip-slip-vulnerability), [PEP 706](https://peps.python.org/pep-0706/), [Atomic Commit in SQLite](https://www.sqlite.org/atomiccommit.html), [zstd seekable format](https://github.com/facebook/zstd/blob/dev/contrib/seekable_format/zstd_seekable_compression_format.md) | reading for safe unpacking, safe writing and reading single parts |

**Two earlier versions,** one made with Claude and one with Gemini, are the direct parents. The engine comes from the Claude version; most commands and Python names, and many ideas, from the Gemini version.

**How the work was done:** [Autoresearch with Coding Agents](https://arxiv.org/abs/2607.18064) (Askarbekuly et al., 2026), [The Reusable Holdout](https://research.google/blog/the-reusable-holdout-preserving-validity-in-adaptive-data-analysis/) and [An Auditable AI Agent Loop](https://arxiv.org/abs/2603.17381) (Shin, 2026) shaped the rules for hidden test data, plans before runs, and a log of every try.

## 3. Looked at, tested or compared, not in glasspack
- **Numbers:** [Pcodec](https://arxiv.org/abs/2502.06112) (tested, rejected), [ALP](https://github.com/cwida/ALP), [Gorilla](https://www.vldb.org/pvldb/vol8/p1816-teller.pdf), [Chimp](https://www.vldb.org/pvldb/vol15/p3058-liakos.pdf), [FastLanes](https://www.vldb.org/pvldb/vol16/p2132-afroozeh.pdf) and its [file format](https://ir.cwi.nl/pub/35881/35881.pdf), [QuaRs](https://arxiv.org/abs/2501.12929), [Arrow's comparison of float compression](https://github.com/martinradev/arrow-fp-compression-bench).
- **Tables and strings:** [FSST](https://www.vldb.org/pvldb/vol13/p2649-boncz.pdf), [Virtual](https://arxiv.org/abs/2410.14066), [Exploiting Column Correlations for Compression](https://homepages.cwi.nl/~boncz/msc/2023-ThomasGlas.pdf) (Glas, thesis, 2023), [Blitzcrank](https://arxiv.org/abs/2406.13107), [Optimizing Data Compression via Data Reordering](https://www.eecs.yorku.ca/~aan/research/paper/Cascon2024_Qinxin.pdf), [Lance](https://arxiv.org/abs/2504.15247), [High-Ratio Compression for Machine-Generated Data](https://arxiv.org/abs/2311.13947).
- **Logs:** [LogFold](https://arxiv.org/abs/2603.20618), [LogLite](https://arxiv.org/abs/2507.10337) (its idea measured, rejected), [LogShrink](https://arxiv.org/abs/2309.09479), [Logzip](https://arxiv.org/abs/1910.00409), [Denum](https://arxiv.org/abs/2408.05760), [LogPrism](https://arxiv.org/abs/2601.17482), [Drain](https://jiemingzhu.github.io/pub/pjhe_icws2017.pdf), [LogCloud](https://www.vldb.org/pvldb/vol18/p2362-wang.pdf), [On the Feasibility of Parser-based Log Compression](https://yangwang83.github.io/papers/fast21-wei.pdf).
- **JSON:** [JSON Tiles](https://db.cit.tum.de/~durner/papers/json-tiles-sigmod21.pdf), [JSON BinPack](https://arxiv.org/abs/2211.12799), [Parquet's variant type](https://github.com/apache/parquet-format/blob/master/VariantShredding.md).
- **Text and code:** [Frequency-Ordered Tokenization](https://arxiv.org/abs/2602.22958) (Kalcher, 2026), [Large Text Compression Benchmark](https://mattmahoney.net/dc/text.html) (Mahoney), [On Compression of Parse Trees](https://users.aalto.fi/~tarhio/papers/spi.pdf) (Tarhio), [On the Compressibility of Large-scale Source Code Datasets](https://upsilon.cc/~zack/research/publications/jss-2025-swh-compression.pdf), [Recursive Graph Bisection](https://arxiv.org/abs/1602.08820), [Relative Lempel-Ziv](https://arxiv.org/abs/1106.2587), [Kanzi](https://github.com/flanglet/kanzi-cpp).
  Not read, abstract or summary only: JSZap (Livshits et al.), [LLM-based Source Code Compression](https://arxiv.org/abs/2607.24192).
- **Grammar compression** (a prototype of our own, not in glasspack): [MR-RePair](https://arxiv.org/abs/1811.04596), [Practical and Effective Re-Pair](https://arxiv.org/abs/1704.08558), [induced suffix sorting](https://arxiv.org/abs/1711.03205), [repetition-aware grammars](https://arxiv.org/abs/1910.13479), [OnPair](https://arxiv.org/abs/2508.02280), GLZA 0.12 (Kennon Conrad, Apache-2.0; measured from the copy at [kidq330/GLZA](https://github.com/kidq330/GLZA), not the author's own), Re-Pair and Sequitur by way of Wikipedia, [libbsc](https://github.com/IlyaGrebnov/libbsc) (Ilya Grebnov, Apache-2.0; measured), 7-Zip's PPMd (Igor Pavlov, after Dmitry Shkarin; measured), [ppmd-rust](https://docs.rs/crate/ppmd-rust/1.6.0) (looked at).
- **Our own text coder** (in `--small`): the ideas of [libbsc](https://github.com/IlyaGrebnov/libbsc) 3.4.1, none of its code or tables; its packer uses [libsais](https://github.com/IlyaGrebnov/libsais) 2.10.4 (Ilya Grebnov, Apache-2.0) through the crate `libsais-sys` 0.2.0 (Felix Leander Droop, MIT or Apache-2.0).
- **Archive formats and tools:** squashfs, [DwarFS](https://github.com/mhx/dwarfs), wimlib, [pixz](https://github.com/vasi/pixz), [zpaq](https://mattmahoney.net/dc/zpaq.html), 7-Zip, borg, restic, Parquet, ORC, HDF5, Blosc2, Zarr, [ugrep](https://github.com/Genivia/ugrep) and its indexer, [ratarmount](https://github.com/mxmlnkn/ratarmount).
- **Agents and measuring:** [Reward Hacking Challenges Oversight](https://arxiv.org/abs/2609.28614) (not read), [AutoResearch-RL](https://arxiv.org/abs/2603.07300), [AIRA_2](https://arxiv.org/abs/2603.26499), [Harness²](https://arxiv.org/abs/2610.14224), [autoresearch](https://github.com/karpathy/autoresearch), [Duet Benchmarking](https://arxiv.org/abs/2001.05811).
- **From the study for the Gemini version** (names only, not checked by us): PIDS (VLDB 2020), LeCo (SIGMOD 2024), LogCrisp (USENIX ATC 2025), LogNexus (ISSTA 2026), ZipNN, Magika, Pollock (PVLDB 2023), Odess (ICDE 2021), Finesse (FAST 2019), TurboPFor.

## 4. Logo
Drawn by our own script. No font, stock picture or other person's drawing is used (`design/logo/README.md`).

The photo of a real glass frog in `README.md` is by [Geoff Gallice](https://www.flickr.com/photos/11014423@N07/6528762233), CC BY 2.0, shown from [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Flickr_-_ggallice_-_Glass_frog_(4)_cropped.jpg). It is not in this repository.

## 5. Test data
Only for measuring; none of it is part of glasspack or of this repository. Large files were cut to their first 10 MB.

| Data | From | Licence |
|---|---|---|
| Covid-19 cases per US county | [CSSE at Johns Hopkins University](https://github.com/CSSEGISandData/COVID-19) | CC BY 4.0 |
| Power use of one household | [UCI Machine Learning Repository, 235](https://archive.ics.uci.edu/dataset/235) | CC BY 4.0 |
| Bike sharing | [UCI, 275](https://archive.ics.uci.edu/dataset/275) | CC BY 4.0 |
| Cities of the world | [GeoNames](https://www.geonames.org/export/) | CC BY 4.0 |
| Energy | [Our World in Data](https://github.com/owid/energy-data) | CC BY 4.0, parts from others |
| Earthquakes, January 2024 | [US Geological Survey](https://earthquake.usgs.gov/fdsnws/event/1/) | US government; terms not confirmed |
| School maths questions, GSM8K | [OpenAI](https://github.com/openai/grade-school-math) | MIT |
| Chats, OASST1 | [OpenAssistant](https://huggingface.co/datasets/OpenAssistant/oasst1) | Apache-2.0 |
| Chats, held back | [hh-rlhf](https://huggingface.co/datasets/Anthropic/hh-rlhf); [Ubuntu IRC logs](https://irclogs.ubuntu.com) | MIT; none stated |
| Prose, held back | Project Gutenberg [1342](https://www.gutenberg.org/ebooks/1342), [2229](https://www.gutenberg.org/ebooks/2229) | public domain in the USA |
| Code, held back | [flask](https://github.com/pallets/flask), [express](https://github.com/expressjs/express), [gin](https://github.com/gin-gonic/gin) | BSD-3-Clause, MIT, MIT |
| Date formats, CLDR 45 | [Unicode](https://www.npmjs.com/package/cldr-dates-full) | Unicode-3.0 |
| Borders of countries | [Natural Earth](https://github.com/nvkelso/natural-earth-vector) | public domain |
| Countries of the world | [mledoze/countries](https://github.com/mledoze/countries) | ODbL |
| GitHub's description of its API | [GitHub](https://github.com/github/rest-api-description) | MIT |
| One hour of public GitHub events | [GH Archive](https://www.gharchive.org/) | none stated |
| Web server log of NASA, 1995 | [Internet Traffic Archive](https://ita.ee.lbl.gov/html/contrib/NASA-HTTP.html) | may be freely redistributed |
| System logs: HPC, SSH, OpenStack, HealthApp, Mac, Zookeeper, Apache, Linux | [Loghub](https://zenodo.org/records/8196385) | CC BY 4.0 |
| Logins on a Linux server | [SecRepo](https://www.secrepo.com/) | CC BY 4.0 |
| Source code of Redis 7.2.4 | [Redis](https://download.redis.io/releases/) | BSD-3-Clause, not looked up |
| Shakespeare, complete | [Project Gutenberg, 100](https://www.gutenberg.org/ebooks/100) | public domain in the US, not looked up |
| tldr pages | [tldr-pages](https://github.com/tldr-pages/tldr) | CC BY 4.0 |

Also files that came with programs on the author's computer, and private files, which are not named.

## 6. How it was made
Directed and decided by the author. Code, experiments and texts were written with Claude (Anthropic) and, for the earlier version, Gemini (Google). Pages that were opened once and led to nothing are not listed; the logs of the Gemini version were not searched for sources, only its written study was.

The benchmark in `README.md` uses all files in the table above. The logs in its example are SSH and OpenStack from Loghub. The files in `examples/` are made up.
