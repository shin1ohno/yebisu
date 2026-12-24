#!/usr/bin/env python3
"""Break the app on purpose and require the named evidence to fail.

A machine proof counts only when a deliberate break of the claim makes it fail
(docs/device-session.md). device-check/breaks/*.json lists the breaks:

    {"id": "...", "file": "crates/...", "old": "...", "new": "...",
     "tests": ["module::tests::name"], "package": "yebisu"}

For each break: replace `old` (it must occur once) with `new`, build, run the
tests, require every one of them to run and to fail, and restore the bytes. A
break that does not compile proves nothing and is an error. The tests must pass
without the break, checked first in one run.

    python3 scripts/device_check/breaks.py [--shard K/N] [--only ID ...] [--out FILE]
    python3 scripts/device_check/breaks.py --anchors     # no build: every `old` occurs once
"""
import argparse
import json
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BREAKS = ROOT / "device-check" / "breaks"
RESULT = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)", re.M)
MISSING = re.compile(r"error(?:\[E\d+\])?: ")


class BreakError(Exception):
    pass


def load(folder=BREAKS):
    found, seen = [], set()
    for path in sorted(folder.glob("*.json")):
        for one in json.loads(path.read_text(encoding="utf-8")):
            if one["id"] in seen:
                raise BreakError(f"break {one['id']} appears twice")
            if not one["tests"] or one["old"] == one["new"]:
                raise BreakError(f"break {one['id']} changes nothing or names no test")
            seen.add(one["id"])
            found.append({"package": "yebisu", **one})
    return found


def anchor(one, root=ROOT):
    """Why the break cannot be applied, or None."""
    path = root / one["file"]
    if not path.is_file():
        return f"{one['id']}: no file {one['file']}"
    count = path.read_text(encoding="utf-8").count(one["old"])
    return None if count == 1 else f"{one['id']}: `old` occurs {count} times in {one['file']}"


def shard(breaks, text):
    """Shard K of N, by file, so one shard rebuilds the same code."""
    index, count = (int(part) for part in text.split("/"))
    if not 1 <= index <= count:
        raise BreakError(f"no shard {text}")
    files = sorted({one["file"] for one in breaks}, key=lambda name: (-sum(one["file"] == name for one in breaks), name))
    load_of, where = [0] * count, {}
    for name in files:
        lightest = load_of.index(min(load_of))
        where[name] = lightest
        load_of[lightest] += sum(one["file"] == name for one in breaks)
    return [one for one in breaks if where[one["file"]] == index - 1]


def cargo(package, tests, runner):
    """(built, results by test name, output)."""
    command = [*runner, "test", "--locked", "-p", package, "--", "--exact", *tests]
    done = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    output = done.stdout + done.stderr
    return "Running unittests" in output or "Running tests" in output, dict(RESULT.findall(output)), output


def judge(tests, built, results):
    """Whether the break was noticed by every named test, and why not."""
    if not built:
        return False, "the break does not compile"
    absent = [name for name in tests if name not in results]
    if absent:
        return False, f"did not run: {', '.join(absent)}"
    passed = [name for name in tests if results[name] != "FAILED"]
    return (False, f"still pass: {', '.join(passed)}") if passed else (True, "")


def run(breaks, runner, report):
    for package in sorted({one["package"] for one in breaks}):
        tests = sorted({name for one in breaks if one["package"] == package for name in one["tests"]})
        built, results, output = cargo(package, tests, runner)
        wrong = [name for name in tests if results.get(name) != "ok"]
        if not built or wrong:
            raise BreakError(f"these must pass without a break: {wrong[:10]}\n{output[-2000:]}")
    for one in breaks:
        path = ROOT / one["file"]
        original = path.read_bytes()
        start = time.monotonic()
        try:
            path.write_text(original.decode("utf-8").replace(one["old"], one["new"]), encoding="utf-8")
            built, results, output = cargo(one["package"], one["tests"], runner)
        finally:
            path.write_bytes(original)
        killed, why = judge(one["tests"], built, results)
        if not built:
            why += ": " + next((line for line in output.splitlines() if MISSING.match(line)), "")
        report({"id": one["id"], "killed": killed, "why": why, "tests": one["tests"],
                "seconds": round(time.monotonic() - start)})


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--shard")
    parser.add_argument("--only", nargs="+", default=[])
    parser.add_argument("--anchors", action="store_true")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--cargo", default="cargo", help="the command that runs cargo")
    options = parser.parse_args(arguments)
    breaks = load()
    unusable = [why for why in map(anchor, breaks) if why]
    if options.anchors or unusable:
        print("\n".join(unusable) or f"{len(breaks)} breaks, every anchor occurs once")
        return 1 if unusable else 0
    if options.only:
        breaks = [one for one in breaks if one["id"] in options.only]
    if options.shard:
        breaks = shard(breaks, options.shard)
    results = []

    def report(result):
        results.append(result)
        print(f"{'killed  ' if result['killed'] else 'SURVIVED'} {result['id']} {result['seconds']}s {result['why']}", flush=True)
        if options.out:
            options.out.write_text(json.dumps(results, indent=1) + "\n", encoding="utf-8")

    run(breaks, options.cargo.split(), report)
    survived = [result["id"] for result in results if not result["killed"]]
    print(f"{len(results)} breaks, {len(survived)} survived")
    return 1 if survived else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
