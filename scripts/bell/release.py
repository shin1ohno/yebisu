"""The files of a yebisu-bell release: archives, SHA256SUMS and the release text.

    version               print this build's version: Cargo's, "-", the run number
    pack --program FILE --target TARGET --version VERSION --out DIR
                          put one built program into its archive
    collect --dir DIR --version VERSION --repository OWNER/NAME --commit SHA
                          write SHA256SUMS and notes.md for all archives

install.sh reads the names made here. The version ends in the number of the
workflow run, so two builds of one source version never share a name, and a run
is never published twice. Standard library only; run with `python3 -I -B`.
"""
import argparse
import gzip
import hashlib
import io
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parents[2]
TARGETS = ("aarch64-apple-darwin", "aarch64-unknown-linux-musl", "x86_64-unknown-linux-musl")
VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+-[1-9][0-9]*")
SUMS = "SHA256SUMS"
NOTES = "notes.md"
# What a program must be accompanied by.
TEXTS = ("LICENSE", "NOTICE")


def cargo_version(root=ROOT):
    return tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]


def release_version(run_number, root=ROOT):
    version = f"{cargo_version(root)}-{run_number}"
    if not VERSION.fullmatch(version):
        raise ValueError("GITHUB_RUN_NUMBER and Cargo's version must make a version like 0.1.1-12")
    return version


def tag(version):
    return f"bell-v{version}"


def folder(version, target):
    return f"yebisu-bell-{version}-{target}"


def archive_bytes(entries, name):
    """The same content gives the same bytes: no time, no user, a fixed order."""
    tar_bytes = io.BytesIO()
    with tarfile.open(fileobj=tar_bytes, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        for filename, content, mode in entries:
            item = tarfile.TarInfo(f"{name}/{filename}")
            item.size, item.mode = len(content), mode
            tar.addfile(item, io.BytesIO(content))
    return gzip.compress(tar_bytes.getvalue(), compresslevel=9, mtime=0)


def pack(program, target, version, out, root=ROOT):
    if target not in TARGETS:
        raise ValueError(f"target must be one of {', '.join(TARGETS)}")
    if not VERSION.fullmatch(version):
        raise ValueError("version must look like 0.1.1-12")
    # install.sh asks the same and would refuse a program that says otherwise.
    said = subprocess.run([program.resolve(), "--version"], capture_output=True, text=True, timeout=60, check=False)
    if said.returncode != 0 or said.stdout != f"yebisu-bell {version}\n":
        raise ValueError("the program does not call itself yebisu-bell " + version)
    entries = [("yebisu-bell", program.read_bytes(), 0o755)]
    entries += [(name, (root / name).read_bytes(), 0o644) for name in TEXTS]
    name = folder(version, target)
    out.mkdir(parents=True, exist_ok=True)
    archive = out / f"{name}.tar.gz"
    with archive.open("xb") as stream:
        stream.write(archive_bytes(entries, name))
    return archive


def notes(version, repository, commit, sums_digest):
    script = f"https://raw.githubusercontent.com/{repository}/{commit}/scripts/bell/install.sh"
    return f"""yebisu-bell {version} (`{commit}`)。手順は docs/bell-release.md にあります。

このドラフトを公開した後、各ホストで同じ1行を実行します（Linux x86_64・aarch64、Apple silicon の Mac）。

```sh
curl -fsSL {script} | sh -s -- --version {version} --sums {sums_digest}
```

ビルドの出どころは次のコマンドで確かめられます。

```sh
gh attestation verify yebisu-bell-{version}-*.tar.gz --repo {repository}
```
"""


def collect(directory, version, repository, commit):
    if not VERSION.fullmatch(version):
        raise ValueError("version must look like 0.1.1-12")
    if not re.fullmatch(r"[0-9a-f]{40}", commit) or not re.fullmatch(r"[\w.-]+/[\w.-]+", repository):
        raise ValueError("repository must be OWNER/NAME and commit a full identifier")
    expected = [f"{folder(version, target)}.tar.gz" for target in TARGETS]
    found = sorted(path.name for path in directory.iterdir())
    if found != sorted(expected):
        raise ValueError("a release needs exactly the archives of its three targets")
    sums = "".join(f"{hashlib.sha256((directory / name).read_bytes()).hexdigest()}  {name}\n" for name in expected)
    (directory / SUMS).write_text(sums)
    digest = hashlib.sha256(sums.encode()).hexdigest()
    (directory / NOTES).write_text(notes(version, repository, commit, digest))
    return digest


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("version")
    packer = commands.add_parser("pack")
    packer.add_argument("--program", type=Path, required=True)
    packer.add_argument("--target", required=True)
    packer.add_argument("--version", required=True)
    packer.add_argument("--out", type=Path, required=True)
    collector = commands.add_parser("collect")
    collector.add_argument("--dir", type=Path, required=True)
    collector.add_argument("--version", required=True)
    collector.add_argument("--repository", required=True)
    collector.add_argument("--commit", required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "version":
            print(release_version(os.environ.get("GITHUB_RUN_NUMBER", "")))
        elif args.command == "pack":
            print(pack(args.program, args.target, args.version, args.out))
        else:
            print(collect(args.dir, args.version, args.repository, args.commit))
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
