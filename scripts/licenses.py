#!/usr/bin/env python3
"""python3 scripts/licenses.py: writes THIRD-PARTY-LICENSES.md, the licence texts of all that is compiled into the program. Run it when Cargo.lock changes.

A library that offers a choice is used under MIT, else under the first of BSL, BSD, CC0 and Apache that it offers.
"""
import glob, json, os, subprocess, sys
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
def run(*a): return subprocess.run(a, cwd=ROOT, capture_output=True, text=True, check=True).stdout
SYSTEMS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]   # one list for all: some libraries are only in the program of one system
packages, linked = {}, set()
for system in SYSTEMS:
    m = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", system)); packages |= {p["id"]: p for p in m["packages"]}; nodes = {n["id"]: n for n in m["resolve"]["nodes"]}; seen, todo = set(), [m["resolve"]["root"]]
    while todo:
        i = todo.pop()
        if i in seen or any("proc-macro" in t["kind"] for t in packages[i]["targets"]): continue
        seen.add(i); todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    linked |= seen
PREFER = ["LICENSE-MIT", "LICENSE.BSD-3-Clause", "LICENSE", "LICENSE_CC0", "LICENSE-MIT0", "LICENSE-APACHE"]
MORE = {"zstd-sys": [("Zstandard, the C library (used under BSD, not under the GPL it also offers)", "zstd/LICENSE")], "lzma-sys": [("liblzma, the C library of XZ Utils", "xz-5.2/COPYING")],
        "libsais-sys": [("libsais, the C library", "libsais/LICENSE")], "regex-syntax": [("Unicode tables in regex-syntax", "src/unicode_tables/LICENSE-UNICODE")]}
texts = {}   # text -> names
def take(name, path): texts.setdefault(open(path, encoding="utf-8").read().replace("\r\n", "\n").strip(), []).append(name)
for p in sorted((packages[i] for i in linked), key=lambda p: p["name"]):
    if p["source"] is None: continue   # ours
    d = os.path.dirname(p["manifest_path"]); name = f"{p['name']} {p['version']} ({p['license']})"
    there = {f.lower(): f for f in sorted(os.listdir(d), reverse=True)}; f = next((there[f.lower()] for f in PREFER if f.lower() in there), None)   # some write the names in small letters
    if not f: sys.exit(f"no licence text for {name}")
    take(name, os.path.join(d, f))
    if f == "LICENSE.BSD-3-Clause" and os.path.exists(os.path.join(d, "LICENSE.BSD-2-Clause")): take(name, os.path.join(d, "LICENSE.BSD-2-Clause"))
    for what, f in MORE.get(p["name"], []):
        if not os.path.exists(os.path.join(d, f)): sys.exit(f"{name} has no {f}")
        take(what, os.path.join(d, f))
rust = os.path.join(run("rustc", "--print", "sysroot").strip(), "share/doc/rust"); take(f"The Rust standard library, {run('rustc', '--version').split(' (')[0]} (MIT OR Apache-2.0)", next(p for p in (f"{rust}/LICENSE-MIT", *glob.glob(f"{rust}/licenses/MIT.txt")) if os.path.exists(p)))
out = ["# Licences of the libraries inside glasspack\n", "glasspack itself is under the MIT licence (`LICENSE`). The program also contains the libraries below, each under its own licence.", "Made by `scripts/licenses.py`.\n"]
for t, names in sorted(texts.items(), key=lambda x: x[1][0].lower()): out += ["## " + names[0], *[f"The same text also holds for {n}." for n in names[1:]], "", "```text", t, "```", ""]
open(os.path.join(ROOT, "THIRD-PARTY-LICENSES.md"), "w", encoding="utf-8").write("\n".join(out)); print(len(texts), "texts for", sum(map(len, texts.values())), "names")
