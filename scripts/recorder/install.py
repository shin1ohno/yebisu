#!/usr/bin/env python3
"""Build the recorder on this host and install it as a service of this account.

    python3 scripts/recorder/install.py [--build-only] [--dry-run]

Builds yebisu-recorder alone, in a workspace of its own under
target/recorder: the app's dependencies (GPUI and its forks) are neither
fetched nor built. The versions are those of Cargo.lock. Running it again
brings a new version in; keys, settings and recordings stay.

Runs on Python 3.9, which a Mac has of itself: so nothing here reads TOML.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
CRATES = ("yebisu-recall", "yebisu-recorder")
# Tools that a host may lack, and who asks for them.
TOOLS = {
    "cargo": "Rust; https://rustup.rs installs it for this account",
    "cc": "a C compiler; on macOS `xcode-select --install`, on Debian `apt install gcc`",
    "git": "git",
}


class Refused(Exception):
    """Something the owner has to do first."""


def missing(which=shutil.which) -> list[str]:
    return [f"{name} is missing: {why}" for name, why in TOOLS.items() if which(name) is None]


def manifest(text: str) -> str:
    """The workspace's manifest with the recorder's crates alone.

    Its [workspace.dependencies] may name anything: cargo fetches only what a
    member uses. A patch, however, is fetched whether it is used or not.
    """
    members = ", ".join(f'"crates/{name}"' for name in CRATES)
    text, found = re.subn(r"(?m)^members = \[.*\]$", f"members = [{members}]", text)
    if found != 1:
        raise Refused("Cargo.toml has no line `members = [...]`")
    # Every table after the first patch goes, whatever it is called.
    return re.split(r"(?m)^\[patch\b", text)[0]


def packages(lock: str) -> set[tuple[str, str, str]]:
    """Name, version and source of each package; cargo writes one of them to a line."""
    found = set()
    for block in re.split(r"(?m)^\[\[package\]\]$", lock)[1:]:
        said = dict(re.findall(r'(?m)^(name|version|source) = "(.*)"$', block))
        found.add((said["name"], said["version"], said.get("source", "")))
    return found


def channel(toolchain: str) -> str:
    found = re.findall(r'(?m)^channel = "([^"]+)"$', toolchain)
    if len(found) != 1:
        raise Refused("rust-toolchain.toml has no line `channel = ...`")
    return found[0]


def unknown(before: str, after: str) -> list[str]:
    """What cargo would build although the repository's lock does not name it."""
    return sorted(f"{name} {version}" for name, version, _ in packages(after) - packages(before))


def lay_out(work: Path) -> None:
    """Copies what the build reads. Unchanged files keep their time, so that a
    second run builds only what changed."""
    crates = work / "crates"
    for name in CRATES:
        kept = set()
        for file in sorted((ROOT / "crates" / name).rglob("*")):
            if file.is_file():
                place = crates / file.relative_to(ROOT / "crates")
                kept.add(place)
                put(place, file.read_bytes())
        for file in sorted((crates / name).rglob("*")):
            if file.is_file() and file not in kept:
                file.unlink()
    put(work / "Cargo.toml", manifest((ROOT / "Cargo.toml").read_text("utf-8")).encode())
    put(work / "Cargo.lock", (ROOT / "Cargo.lock").read_bytes())
    pinned = channel((ROOT / "rust-toolchain.toml").read_text("utf-8"))
    # Without the targets and components that only the app needs.
    text = f'[toolchain]\nchannel = "{pinned}"\nprofile = "minimal"\n'
    put(work / "rust-toolchain.toml", text.encode())


def put(place: Path, content: bytes) -> None:
    if place.is_file() and place.read_bytes() == content:
        return
    place.parent.mkdir(parents=True, exist_ok=True)
    place.write_bytes(content)


def build(work: Path) -> Path:
    guard = [sys.executable, str(ROOT / "scripts/guarded.py")]
    # The rules of session-search come from a repository that may be private:
    # git asks for the owner's own credentials, cargo cannot.
    env = {**os.environ, "CARGO_NET_GIT_FETCH_WITH_CLI": "true"}
    env.pop("CARGO_TARGET_DIR", None)
    before = (work / "Cargo.lock").read_text("utf-8")
    # Drops the app's packages from the copied lock, and adds nothing.
    subprocess.run([*guard, "cargo", "update", "--workspace"], cwd=work, env=env, check=True)
    added = unknown(before, (work / "Cargo.lock").read_text("utf-8"))
    if added:
        raise Refused("not in Cargo.lock: " + ", ".join(added))
    command = ["cargo", "build", "--release", "--locked", "--package", "yebisu-recorder"]
    subprocess.run([*guard, *command], cwd=work, env=env, check=True)
    return work / "target/release/yebisu-recorder"


def main() -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n", 1)[0])
    parser.add_argument("--build-only", action="store_true", help="print where the program is")
    parser.add_argument("--dry-run", action="store_true", help="say what install would do")
    given = parser.parse_args()
    lacking = missing()
    if lacking:
        print("\n".join(lacking), file=sys.stderr)
        return 1
    work = ROOT / "target/recorder"
    try:
        lay_out(work)
        program = build(work)
    except (Refused, subprocess.CalledProcessError) as error:
        print(f"install: {error}", file=sys.stderr)
        return 1
    if given.build_only:
        print(program)
        return 0
    extra = ["--dry-run"] if given.dry_run else []
    return subprocess.run([program, "install", *extra], check=False).returncode


if __name__ == "__main__":
    raise SystemExit(main())
