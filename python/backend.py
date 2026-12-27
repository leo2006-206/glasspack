"""Makes the wheel: one file with the module glasspack.py and the program glass. pip calls `build_wheel`; by hand:

    python3 python/backend.py FOLDER            builds the program and writes FOLDER/glasspack-VERSION-py3-none-PLATFORM.whl

It needs Rust (cargo), and nothing else for Python. The program is built in a temporary folder, or in $CARGO_TARGET_DIR if that is set.
"""
import base64, hashlib, os, re, shutil, struct, subprocess, sys, sysconfig, tempfile, zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LICENSES = ["LICENSE", "THIRD-PARTY-LICENSES.md"]
ABOUT = """Project-URL: Source, HOME
Project-URL: Help, HOME/blob/main/HELP.md
Project-URL: Changes, HOME/blob/main/CHANGELOG.md
Project-URL: Issues, HOME/issues
Keywords: compression,archive,logs,csv,json
Classifier: Development Status :: 4 - Beta
Classifier: Environment :: Console
Classifier: Intended Audience :: Developers
Classifier: Operating System :: SYSTEM
Classifier: Programming Language :: Python :: 3
Classifier: Programming Language :: Rust
Classifier: Topic :: System :: Archiving :: Compression
"""
SYSTEMS = {"linux": "POSIX :: Linux", "darwin": "MacOS", "win32": "Microsoft :: Windows"}


def read(name):
    with open(os.path.join(ROOT, name), encoding="utf-8") as f: return f.read()


def cargo(key): return re.search(rf'^{key} = "(.*)"$', read("Cargo.toml").split("\n[", 2)[0], re.M)[1]


def build(target):
    """The path of the program."""
    if not shutil.which("cargo"): raise SystemExit("glasspack is written in Rust, and there is no cargo here: install Rust (https://rustup.rs), or install a ready wheel")
    home = os.path.expanduser("~")
    env = {**os.environ, "CARGO_TARGET_DIR": target, "CARGO_PROFILE_RELEASE_STRIP": "debuginfo"}  # what debuggers need, five sixths of the file; the program does the same without
    # the oldest macOS: the first there is for Apple silicon; on Intel the first that can set the time of a file by its number (futimens)
    if sys.platform == "darwin": env.setdefault("MACOSX_DEPLOYMENT_TARGET", "11.0" if os.uname().machine == "arm64" else "10.13")
    if "RUSTFLAGS" not in env and "CARGO_ENCODED_RUSTFLAGS" not in env: env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([f"--remap-path-prefix={home}=~",  # messages name source files: without whose computer it was
        *(["-Ctarget-feature=+crt-static"] if os.name == "nt" else [])])  # Windows: see .cargo/config.toml, which this replaces
    if subprocess.run(["cargo", "build", "--release", "--locked", "--bin", "glass"], cwd=ROOT, env=env, stdout=sys.stderr).returncode: raise SystemExit("cargo could not build glasspack; what it says is above")
    return os.path.join(target, "release", "glass" + (sysconfig.get_config_var("EXE") or ""))


def platform(exe):
    """The systems that the program runs on, as the name of a wheel says it."""
    here = re.sub(r"[-.]", "_", sysconfig.get_platform())
    return linux(exe, here) if here.startswith("linux_") else macos(exe, here) if here.startswith("macosx_") else windows(exe) if here.startswith("win") else here


def windows(exe):
    """What the program was built for; the Python that builds can be of another kind."""
    with open(exe, "rb") as f: b = f.read(4096)
    at = int.from_bytes(b[60:64], "little"); return {0x8664: "win_amd64", 0xaa64: "win_arm64", 0x14c: "win32"}[int.from_bytes(b[at + 4:at + 6], "little")]


def macos(exe, here):
    """macosx_X_Y with the oldest macOS that the program asks for, and its processor: both stand in the program. Python itself may have been built for others (universal2)."""
    with open(exe, "rb") as f: b = f.read(1 << 16)
    magic, cpu, _, _, n = struct.unpack_from("<5I", b); arch = {0x0100000C: "arm64", 0x01000007: "x86_64"}.get(cpu); at = 32
    if magic != 0xFEEDFACF or not arch: raise SystemExit(f"{exe} is not a program for macOS on arm64 or x86_64")
    for _ in range(n):
        kind, size = struct.unpack_from("<2I", b, at)
        if kind in (0x32, 0x24):  # LC_BUILD_VERSION: system, oldest version; LC_VERSION_MIN_MACOSX: oldest version
            v = struct.unpack_from("<I", b, at + (12 if kind == 0x32 else 8))[0]; major, minor = v >> 16, v >> 8 & 255
            return f"macosx_{major}_{minor if major < 11 else 0}_{arch}"  # from 11 on installers know only the first number
        at += size
    raise SystemExit(f"{exe} does not say which macOS it needs")


def linux(exe, here):
    """manylinux_X_Y with the oldest glibc that has every version the program names. One it needs only `WEAK`ly counts too: without it the program runs, but the system prints a warning each time."""
    try: said = subprocess.run(["readelf", "-VW", exe], capture_output=True, text=True, env={**os.environ, "LC_ALL": "C"}).stdout
    except OSError: return here
    need = [(int(a), int(b)) for a, b in re.findall(r"Name: GLIBC_(\d+)\.(\d+)", said)]
    return "manylinux_{}_{}_{}".format(*max(need), here.split("_", 1)[1]) if need else here  # another libc: only for this computer


def wheel(folder, exe):
    """Writes the wheel, and returns its name. The same input gives the same bytes."""
    version = cargo("version"); tag = f"py3-none-{platform(exe)}"; info = f"glasspack-{version}.dist-info"; name = f"glasspack-{version}-{tag}.whl"
    module, n = re.subn(r'^__version__ = "source".*$', f'__version__ = "{version}"', read("python/glasspack.py"), flags=re.M)
    if n != 1: raise SystemExit("glasspack.py has no line for the version")
    with open(exe, "rb") as f: program = f.read()
    meta = f"Metadata-Version: 2.4\nName: glasspack\nVersion: {version}\nSummary: {cargo('description')}\nLicense-Expression: MIT\n{''.join(f'License-File: {x}' + chr(10) for x in LICENSES)}{ABOUT.replace('HOME', cargo('repository')).replace('SYSTEM', SYSTEMS.get(sys.platform, 'OS Independent'))}Requires-Python: >=3.10\nDescription-Content-Type: text/markdown\n\n{read('python/README.md')}"
    files = [("glasspack.py", module.encode(), 0o644), (f"glasspack-{version}.data/scripts/{os.path.basename(exe)}", program, 0o755), (f"{info}/METADATA", meta.encode(), 0o644),
             (f"{info}/WHEEL", f"Wheel-Version: 1.0\nGenerator: glasspack {version}\nRoot-Is-Purelib: false\nTag: {tag}\n".encode(), 0o644), *[(f"{info}/licenses/{x}", read(x).encode(), 0o644) for x in LICENSES]]
    record = "".join(f"{p},sha256={base64.urlsafe_b64encode(hashlib.sha256(b).digest()).rstrip(b'=').decode()},{len(b)}\n" for p, b, _ in files) + f"{info}/RECORD,,\n"
    os.makedirs(folder, exist_ok=True); path = os.path.join(folder, name)
    with zipfile.ZipFile(path + ".part", "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for p, b, mode in [*files, (f"{info}/RECORD", record.encode(), 0o644)]:
            i = zipfile.ZipInfo(p, (1980, 1, 1, 0, 0, 0)); i.external_attr = (0o100000 | mode) << 16; i.create_system = 3; i.compress_type = zipfile.ZIP_DEFLATED; z.writestr(i, b)
    os.replace(path + ".part", path); return name


def build_wheel(wheel_directory, config_settings=None, metadata_directory=None):
    given = os.environ.get("CARGO_TARGET_DIR")
    if given: return wheel(wheel_directory, build(os.path.join(ROOT, given)))
    with tempfile.TemporaryDirectory(prefix="glass-build-") as t: return wheel(wheel_directory, build(t))


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"): sys.exit(__doc__)
    print(os.path.join(sys.argv[1], build_wheel(sys.argv[1])))
