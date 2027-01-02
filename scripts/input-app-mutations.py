#!/usr/bin/env python3
"""Put each past input fault back into the app and require its test to fail.

    input-app-mutations.py [CASE ...]        every case, or only the named ones (F36, F11.1)
    input-app-mutations.py --check-anchors   only: every fault of the app has a case, every anchor is unique
    input-app-mutations.py --list            the cases and their tests

input-mutations.py does the same for the core, which builds in seconds. Here
each case builds the app's tests again, on this computer: what only UIKit does
is not in them. crates/yebisu-input-lab/past-faults.json names the faults
(layer "app") and the test of each. The changes are made in a copy under
target/input-app-mutations, never in the working tree.

Prints `INPUT_MUTATION <case>: <test> CAUGHT|SURVIVED|HUNG|DID NOT COMPILE` for
each case and why the test failed. Exits non-zero unless every case is caught
and the unchanged copy passes.
"""
import argparse
import importlib.util
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from input_app_mutation_cases import CASES, GONE, MECHANISMS, PINNED  # noqa: E402

spec = importlib.util.spec_from_file_location("input_mutations", Path(__file__).with_name("input-mutations.py"))
core = importlib.util.module_from_spec(spec)
sys.modules.setdefault(spec.name, core)
spec.loader.exec_module(core)

ROOT = core.ROOT
SRC = "crates/yebisu/src"
TIMEOUT = 1800


def listed(root=ROOT):
    """{(fault, part): the path of its test}, for the faults of the app."""
    return {key: part["check"] for key, part in core.parts(root).items() if part["layer"] == "app"}


def mechanisms(root=ROOT):
    """{(fault, part): what it does} for each mechanism that is in the source again."""
    sources = "\n".join(path.read_text(encoding="utf-8") for path in sorted((root / SRC).rglob("*.rs")))
    return {key: does for key, (pattern, allowed, does) in MECHANISMS.items() if len(re.findall(pattern, sources)) > allowed}


def problems(cases=CASES, pinned=PINNED, root=ROOT):
    """What keeps the list and the cases from being complete."""
    tests = listed(root)
    covered = [(case.fault, case.part) for case in (*cases, *GONE)] + list(pinned)
    found = [f"{fault} part {part}: a fault of the app without a case" for fault, part in sorted(set(tests) - set(covered))]
    found += [f"{fault} part {part}: a case without a fault of the app" for fault, part in sorted(set(covered) - set(tests))]
    found += [f"{fault} part {part}: two cases" for fault, part in sorted(set(covered)) if covered.count((fault, part)) > 1]
    sources = "\n".join(path.read_text(encoding="utf-8") for path in sorted((root / SRC).rglob("*.rs")))
    names = set(re.findall(r"#\[(?:gpui::)?test\]\s+fn (\w+)\(", sources))
    for (fault, part), test in sorted(tests.items()):
        if (fault, part) in pinned or (fault, part) in MECHANISMS:
            continue
        if test.split("::")[-1] not in names:
            found.append(f"{fault} part {part}: no test {test}")
    found += [f"{fault} part {part}: {does}" for (fault, part), does in sorted(mechanisms(root).items())]
    return found + core.misplaced((*cases, *GONE), root)


def own_version(text):
    """Cargo.toml or Cargo.lock with the workspace's crates at a version of their own."""
    return re.sub(r'(?m)^((?:\[workspace\.package\]\n(?:.+\n)*?|name = "yebisu[\w-]*"\n)version = ")[^"]+("\n(?!source))', r"\g<1>0.0.0-mutation\g<2>", text)


class Copy:
    """The workspace as git knows it, with the changes of the working tree."""

    def __init__(self, jobs, root=ROOT):
        self.root, self.jobs = root, jobs
        self.tree = root / "target" / "input-app-mutations"
        shutil.rmtree(self.tree, ignore_errors=True)
        files = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                               cwd=root, capture_output=True, text=True, check=True).stdout.split("\0")
        for name in filter(None, files):
            if (root / name).is_file():
                (self.tree / name).parent.mkdir(parents=True, exist_ok=True)
                # Without the old time: cargo would take the last run's build for this one's.
                shutil.copyfile(root / name, self.tree / name)
        # Cargo names a build by the version and not by the folder. With that of the working tree, a build of
        # either would be taken for the other's.
        for name in ("Cargo.toml", "Cargo.lock"):
            path = self.tree / name
            path.write_text(own_version(path.read_text(encoding="utf-8")), encoding="utf-8")
        self.changed = {}

    def change(self, case):
        """Makes the copy the original with the changes of `case`."""
        for path, original in self.changed.items():
            (self.tree / path).write_text(original, encoding="utf-8")
        texts = core.mutated(case, self.tree)
        self.changed = {path: (self.tree / path).read_text(encoding="utf-8") for path in texts}
        for path, text in texts.items():
            (self.tree / path).write_text(text, encoding="utf-8")

    def test(self, *names):
        # The dependencies are those of the working tree, so its build of them is used.
        environment = os.environ | {"CARGO_TARGET_DIR": str(self.root / "target"), "CARGO_TERM_COLOR": "never"}
        command = ["cargo", "test", "--locked", "-j", str(self.jobs), "-p", "yebisu", "--bin", "yebisu", "--", "--exact", *names]
        return core.bounded(command, TIMEOUT, cwd=self.tree, env=environment)


def run(cases, jobs):
    tests = listed()
    copy = Copy(jobs)
    gone = [case for case in cases if (case.fault, case.part) in MECHANISMS]
    cases = [case for case in cases if case not in gone]
    wanted = sorted({tests[case.fault, case.part] for case in cases})
    clean = copy.test(*wanted)
    if clean.returncode != 0 or f"running {len(wanted)} test" not in clean.stdout:
        print(clean.stdout)
        print("INPUT_MUTATIONS the unchanged copy FAILS")
        return 1
    failures = 0
    start = time.monotonic()
    for case in gone:
        copy.change(case)
        does = mechanisms(copy.tree).get((case.fault, case.part))
        failures += not does
        print(f"INPUT_MUTATION {case.name}: {tests[case.fault, case.part]} {'CAUGHT ' + does if does else 'SURVIVED'}", flush=True)
    for case in cases:
        test = tests[case.fault, case.part]
        copy.change(case)
        result = copy.test(test)
        word, why = core.verdict(result.stdout, result.returncode, test)
        failures += word != "CAUGHT"
        print(f"INPUT_MUTATION {case.name}: {test} {word} {why}".rstrip(), flush=True)
        if word not in ("CAUGHT", "SURVIVED"):
            print(result.stdout)
    print(f"INPUT_MUTATIONS {len(cases) + len(gone) - failures} of {len(cases) + len(gone)} caught in {time.monotonic() - start:.0f} s")
    return 1 if failures else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("cases", nargs="*", metavar="CASE")
    parser.add_argument("--check-anchors", action="store_true")
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args(argv)
    if found := problems():
        print("\n".join(found), file=sys.stderr)
        return 1
    if args.check_anchors:
        print(f"{len(CASES) + len(GONE)} cases and {len(PINNED)} pins: every fault of the app has one, every anchor is unique, every test exists")
        return 0
    names = set(args.cases)
    chosen = [case for case in (*CASES, *GONE) if not names or {case.name, case.fault} & names]
    unknown = names - {name for case in chosen for name in (case.name, case.fault)}
    if unknown:
        parser.error(f"no such case: {', '.join(sorted(unknown))}")
    if args.list:
        tests = listed()
        for case in chosen:
            print(case.name, tests[case.fault, case.part])
        return 0
    return run(chosen, args.jobs)


if __name__ == "__main__":
    sys.exit(main())
