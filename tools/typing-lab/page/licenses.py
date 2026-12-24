"""Prints the notices of everything third-party that the page ships.

    licenses.py CRATES_TXT V86_PACKAGE_DIR PACKAGES_TXT
"""
import json
from pathlib import Path
import sys

crates, v86, packages = sys.argv[1:]

print("Typing page: licences of what it ships\n")
print("term/: the terminal core and predicted echo of yebisu (Apache-2.0), with these Rust crates:")
for line in sorted({line.removesuffix(" (*)") for line in Path(crates).read_text().splitlines() if line.strip()}):
    name, licence, source = line.split("|")
    print(f"  {name.split(' (')[0]}: {licence or 'see its source'}  {source}")

version = json.loads((Path(v86) / "package.json").read_text())["version"]
print(f"\nvendor/libv86.js, vendor/v86.wasm: v86 {version}, https://github.com/copy/v86\n")
print((Path(v86) / "LICENSE").read_text())

print("""
vm/state.bin: the memory of a small Linux machine, booted once and saved. It
holds unmodified Alpine Linux v3.25 packages for x86 and the files in
tools/typing-lab/page/vm of the yebisu repository. Sources of every package,
with Alpine's patches and build scripts:
  https://gitlab.alpinelinux.org/alpine/aports/-/tree/3.25-stable
  https://distfiles.alpinelinux.org/distfiles/v3.25/
Licences: Linux GPL-2.0-only; bash, nano, readline GPL-3.0-or-later; busybox
GPL-2.0-only; less GPL-3.0-or-later OR BSD-2-Clause; vim Vim; musl MIT;
ncurses X11; zlib Zlib; the remaining libraries as their packages state.
Packages:""")
for line in Path(packages).read_text().splitlines():
    print(f"  {line}")
print("""
Fonts are loaded from Google Fonts under the SIL Open Font License 1.1: Geist,
JetBrains Mono, Noto Sans JP.""")
