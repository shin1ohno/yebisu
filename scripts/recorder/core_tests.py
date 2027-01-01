#!/usr/bin/env python3
"""Run the recorder's tests against a real herdr-core of this host's kind.

    python3 scripts/recorder/core_tests.py [--fetch-only]

Without one these tests skip themselves. The release is that of the app's
client (scripts/release/herdr-core.json in herdr-gpui), taken only with the
checksum written here, and kept in target/recorder-core.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import platform
import subprocess
import sys
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
VERSION = "0.1.13"
PLACE = "https://releases.herdr.dev/core"
SHA256 = {
    "linux-aarch64": "82abc30deaf6e7daeca3c60eefc12708f0210f945c28062674be71fcfde17bd5",
    "linux-x86_64": "d0dbfdd6e060832c629a6aed03687165479baceab5a5545a103490d0e4adab8c",
    "macos-aarch64": "fc1ffba3820b93b0e2faa5394a64b9ff5528f135611b6034469d81c0fa1c37aa",
    "macos-x86_64": "bfb8671d7d40517f8736ec32eb72b823429117db148012a69625afcec582b31d",
}
MOST = 64 << 20
TESTS = ("capture", "program", "whole")


class Refused(Exception):
    """What was fetched is not what was asked for."""


def target(system: str, machine: str) -> str:
    kind = {"Linux": "linux", "Darwin": "macos"}.get(system, system)
    return f"{kind}-{ {'arm64': 'aarch64', 'AMD64': 'x86_64'}.get(machine, machine) }"


def checked(data: bytes, wanted: str) -> bytes:
    found = hashlib.sha256(data).hexdigest()
    if found != wanted:
        raise Refused(f"the archive has the checksum {found}, not {wanted}")
    return data


def unpack(archive: Path, folder: Path) -> Path:
    """The program in the archive, and nothing else of it."""
    with tarfile.open(archive) as files:
        members = [one for one in files if one.isfile() and Path(one.name).name == "herdr-core"]
        if len(members) != 1:
            raise Refused(f"the archive has {len(members)} programs")
        source = files.extractfile(members[0])
        if source is None:
            raise Refused("the program in the archive does not read")
        program = folder / "herdr-core"
        program.write_bytes(source.read(MOST))
    program.chmod(0o755)
    return program


def fetch(kind: str, folder: Path) -> Path:
    if kind not in SHA256:
        raise Refused(f"there is no herdr-core {VERSION} for {kind}")
    folder.mkdir(parents=True, exist_ok=True)
    archive = folder / f"herdr-core-{kind}.tar.gz"
    if not archive.exists():
        # The site answers 403 to Python's own client.
        command = ["curl", "-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--retry", "3",
                   "--max-time", "120", "--max-filesize", str(MOST), f"{PLACE}/{VERSION}/{archive.name}"]
        answer = subprocess.run(command, stdout=subprocess.PIPE, check=False)
        if answer.returncode:
            raise Refused(f"curl could not fetch {archive.name} (exit {answer.returncode})")
        archive.write_bytes(checked(answer.stdout, SHA256[kind]))
    checked(archive.read_bytes(), SHA256[kind])
    return unpack(archive, folder)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--fetch-only", action="store_true")
    options = parser.parse_args()
    try:
        program = fetch(target(platform.system(), platform.machine()), ROOT / "target/recorder-core" / VERSION)
    except (Refused, OSError, tarfile.TarError) as error:
        print(f"core_tests: {error}", file=sys.stderr)
        return 1
    print(program)
    if options.fetch_only:
        return 0
    command = ["cargo", "test", "--locked", "--no-fail-fast", "--package", "yebisu-recorder"]
    for name in TESTS:
        command += ["--test", name]
    # What they measured is worth reading when they pass, too: nobody has a Mac at hand.
    command += ["--", "--show-output"]
    guard = [sys.executable, str(ROOT / "scripts/guarded.py")]
    return subprocess.run([*guard, *command], cwd=ROOT, check=False,
                          env={**os.environ, "YEBISU_HERDR_CORE_TEST_BINARY": str(program)}).returncode


if __name__ == "__main__":
    sys.exit(main())
