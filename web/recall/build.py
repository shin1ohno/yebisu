#!/usr/bin/env python3
"""Build the try-it page's engine for WebAssembly.

    python3 web/recall/build.py [OUT_DIR]

Copies alacritty_terminal from the cargo registry at the version the app's
Cargo.lock pins, leaves out its PTY and event loop, builds, and writes
recall.wasm to OUT_DIR (default: web/recall/target/page).
"""

from __future__ import annotations

import re
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
LEFT_OUT = ("event_loop", "sync", "thread", "tty")
MANIFEST = """[package]
name = "alacritty_terminal"
version = "{version}"
edition = "2024"
license = "Apache-2.0"

[features]
default = []
serde = ["dep:serde", "bitflags/serde", "vte/serde"]

[dependencies]
base64 = "0.22.0"
bitflags = "2.4.1"
log = "0.4"
regex-automata = "0.4.3"
serde = {{ version = "1", features = ["derive", "rc"], optional = true }}
unicode-width = "0.2.0"
vte = {{ version = "0.15.0", default-features = false, features = ["std", "ansi"] }}
"""


def pinned_version() -> str:
    lock = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    found = re.search(r'name = "alacritty_terminal"\nversion = "([^"]+)"', lock)
    if not found:
        raise SystemExit("alacritty_terminal is not in Cargo.lock")
    return found[1]


def copy_emulator(version: str) -> None:
    sources = sorted((Path.home() / ".cargo/registry/src").glob(f"*/alacritty_terminal-{version}"))
    if not sources:
        subprocess.run(["cargo", "fetch", "--locked"], cwd=ROOT, check=True)
        sources = sorted((Path.home() / ".cargo/registry/src").glob(f"*/alacritty_terminal-{version}"))
    if not sources:
        raise SystemExit(f"alacritty_terminal {version} is not in the cargo registry")
    target = HERE / "target/alacritty_terminal"
    shutil.rmtree(target, ignore_errors=True)
    shutil.copytree(sources[0] / "src", target / "src")
    for name in LEFT_OUT:
        shutil.rmtree(target / "src" / name, ignore_errors=True)
        (target / "src" / f"{name}.rs").unlink(missing_ok=True)
    lib = target / "src/lib.rs"
    kept = [
        line
        for line in lib.read_text(encoding="utf-8").splitlines()
        if line not in {f"pub mod {name};" for name in LEFT_OUT}
    ]
    lib.write_text("\n".join(kept) + "\n", encoding="utf-8")
    shutil.copy(sources[0] / "LICENSE-APACHE", target)
    (target / "Cargo.toml").write_text(MANIFEST.format(version=version), encoding="utf-8")


def main() -> None:
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE / "target/page"
    copy_emulator(pinned_version())
    subprocess.run(
        ["cargo", "build", "--release", "--lib", "--target", "wasm32-unknown-unknown"],
        cwd=HERE,
        check=True,
    )
    out.mkdir(parents=True, exist_ok=True)
    built = HERE / "target/wasm32-unknown-unknown/release/yebisu_recall_web.wasm"
    shutil.copy(built, out / "recall.wasm")
    print(f"{out / 'recall.wasm'}: {built.stat().st_size} bytes")


if __name__ == "__main__":
    main()
