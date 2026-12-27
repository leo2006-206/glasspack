#!/usr/bin/env python3
"""python3 scripts/download.py FOLDER: from each wheel in FOLDER makes the download for people without Python, and SHA256SUMS of all. The program is the same file as in the wheel; the same wheel gives the same bytes."""
import glob, gzip, hashlib, io, os, sys, tarfile, zipfile
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# How the wheel ends, the name of the download, the name of the program in it. An Intel Mac ends with _x86_64.whl as Linux does. For Windows a .zip, which it opens by itself
KINDS = [("*linux*_x86_64.whl", "glass-linux-x86_64", "glass"), ("*macosx*_arm64.whl", "glass-macos-arm64", "glass"), ("*macosx*_x86_64.whl", "glass-macos-x86_64", "glass"), ("*win_amd64.whl", "glass-windows-x86_64", "glass.exe")]
if len(sys.argv) != 2: sys.exit(__doc__)
folder = sys.argv[1]; made = []
for kind, NAME, PROGRAM in KINDS:
    wheels = glob.glob(os.path.join(folder, kind))
    if not wheels: continue
    if len(wheels) != 1: sys.exit(f"{folder} must hold one wheel {kind}, and holds {len(wheels)}")
    with zipfile.ZipFile(wheels[0]) as z: program = z.read(next(n for n in z.namelist() if n.endswith(".data/scripts/" + PROGRAM)))
    files = [(PROGRAM, program, 0o755)] + [(n, open(os.path.join(ROOT, n), "rb").read(), 0o644) for n in ("HELP.md", "LICENSE", "THIRD-PARTY-LICENSES.md")]
    b = io.BytesIO(); windows = PROGRAM.endswith(".exe"); out = os.path.join(folder, NAME + (".zip" if windows else ".tar.gz"))
    if windows:
        with zipfile.ZipFile(b, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for name, data, _ in files: i = zipfile.ZipInfo(f"{NAME}/{name}", (1980, 1, 1, 0, 0, 0)); i.create_system = 0; z.writestr(i, data, zipfile.ZIP_DEFLATED)
    else:
        with tarfile.open(fileobj=b, mode="w", format=tarfile.USTAR_FORMAT) as t:
            for name, data, mode in files:
                i = tarfile.TarInfo(f"{NAME}/{name}"); i.size, i.mode, i.mtime = len(data), mode, 315532800; t.addfile(i, io.BytesIO(data))
    with open(out, "wb") as f: f.write(b.getvalue() if windows else gzip.compress(b.getvalue(), 9, mtime=0))
    made += [out, wheels[0]]; print(out)
if not made: sys.exit(f"{folder} holds no wheel that a download is made from")
with open(os.path.join(folder, "SHA256SUMS"), "w") as f:
    for p in sorted(made): f.write(f"{hashlib.sha256(open(p, 'rb').read()).hexdigest()}  {os.path.basename(p)}\n")
