#!/usr/bin/env python3
"""Put each past input fault back into the new core and require its test to fail.

    input-mutations.py [CASE ...]        every case, or only the named ones (F15, F15.2)
    input-mutations.py --check-anchors   only: every core fault has a case, every anchor is unique
    input-mutations.py --list            the cases and their tests
    input-mutations.py --search [--states N] [CASE ...]
        without the named tests: which cases does the general search see, which
        knows nothing of past faults? Every pair of event groups with at most N
        states each, over Find and Add host, counted apart for an iPad and for
        fast typing on one; on a Mac only what neither of them shows.
        It measures the search and never fails a case.
    input-mutations.py --spec [NAME ...]
        the mistakes of scripts/input_spec_cases.py: the named search has to see
        each of them, and has to see nothing in the unchanged copy.
    input-mutations.py --trace [CASE ...]
        what a trace from a device shows of each mistake: the lab records the
        order of the case in the changed copy, and the program of the changed
        copy plays the exported text and nothing else. The unchanged program
        plays it too. The cases in TRACED have to be reproduced. The texts stay
        in target/input-mutations/trace-CASE.txt.

crates/yebisu-input-lab/past-faults.json names the faults and the test that
has to catch each one. A case (scripts/input_mutation_cases.py) is the change
that puts the fault back, in the form it would take in the new core. The
changes are made in a copy under target/input-mutations, never in the working
tree.

Prints `INPUT_MUTATION <case>: <test> CAUGHT|SURVIVED|HUNG|DID NOT COMPILE` for
each case and why the test failed. Exits non-zero unless every case is caught
and the unchanged copy passes.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from input_mutation_cases import CASES  # noqa: E402
from input_spec_cases import SPECS  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
CRATES = ("crates/yebisu-input", "crates/yebisu-input-lab")
RECORDS = "crates/yebisu-input-lab/past-faults.json"
TESTS = "crates/yebisu-input-lab/tests/past_faults"


def replaced(source, before, after):
    count = source.count(before)
    if count != 1:
        raise ValueError(f"anchor must occur exactly once, found {count}: {before!r}")
    return source.replace(before, after, 1)


def parts(root=ROOT):
    """Every part of every record: {(fault, part): part}."""
    records = json.loads((root / RECORDS).read_text(encoding="utf-8"))
    return {(record["id"], at): part for record in records
            for at, part in enumerate([record, *record.get("more", [])])}


def mutated(case, root=ROOT):
    """The files of `case` with its changes: {path: text}."""
    texts = {}
    for path, before, after in case.edits:
        source = texts.get(path) or (root / path).read_text(encoding="utf-8")
        texts[path] = replaced(source, before, after)
    return texts


def misplaced(cases, root=ROOT):
    """Changes that no longer fit the source, or change nothing."""
    found = []
    for case in cases:
        try:
            if all(before == after for _, before, after in case.edits):
                raise ValueError("changes nothing")
            mutated(case, root)
        except (OSError, ValueError) as error:
            found.append(f"{case.name}: {error}")
    return found


def problems(cases=CASES, specs=SPECS, root=ROOT):
    """What keeps the list and the cases from being complete."""
    listed = parts(root)
    core = {key for key, part in listed.items() if part["layer"] == "core"}
    covered = [(case.fault, case.part) for case in cases]
    found = [f"{fault} part {part}: a fault of the core without a case" for fault, part in sorted(core - set(covered))]
    found += [f"{fault} part {part}: a case without a fault of the core" for fault, part in sorted(set(covered) - core)]
    found += [f"{fault} part {part}: two cases" for fault, part in sorted(set(covered)) if covered.count((fault, part)) > 1]
    for fault, part in sorted(core):
        module, _, function = listed[fault, part]["check"].partition("::")
        source = root / TESTS / f"{module}.rs"
        tests = re.findall(rf"#\[test\]\s+fn {re.escape(function)}\(", source.read_text(encoding="utf-8")) if source.is_file() else []
        if len(tests) != 1:
            found.append(f"{fault} part {part}: no test {module}::{function}")
    return found + misplaced((*cases, *specs), root)


def bounded(command, timeout, cpus=None, **options):
    """Runs `command`. After `timeout` seconds it ends with everything it started, and says HUNG."""
    if cpus and hasattr(os, "sched_setaffinity"):
        options["preexec_fn"] = lambda: os.sched_setaffinity(0, sorted(os.sched_getaffinity(0))[-cpus:])
    process = subprocess.Popen(command, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True, **options)
    try:
        output, _ = process.communicate(timeout=timeout)
        return subprocess.CompletedProcess(command, process.returncode, output)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        output, _ = process.communicate()
        return subprocess.CompletedProcess(command, -signal.SIGKILL, f"{output}\nHUNG after {timeout} s\n")
    except BaseException:
        os.killpg(process.pid, signal.SIGKILL)
        raise


class Copy:
    """The two crates in a workspace of their own, built apart from the rest."""

    def __init__(self, jobs, root=ROOT):
        self.home = root / "target" / "input-mutations"
        # Changes start from the sources as they are now, whatever happens to the working tree meanwhile.
        self.source = self.home / "source"
        self.tree = self.home / "tree"
        self.jobs = jobs
        self.changed = set()
        for old in (self.source, self.tree):
            shutil.rmtree(old, ignore_errors=True)
        # Without the old times: cargo would take the last run's changed build for
        # that of an older, unchanged file.
        for crate in CRATES:
            shutil.copytree(root / crate, self.source / crate)
            shutil.copytree(self.source / crate, self.tree / crate, copy_function=shutil.copyfile)
        manifest = (root / "Cargo.toml").read_text(encoding="utf-8")
        members = ", ".join(f'"{crate}"' for crate in CRATES)
        manifest, count = re.subn(r"^members = \[.*?\]$", f"members = [{members}]", manifest, count=1, flags=re.M | re.S)
        if count != 1:
            raise ValueError("the workspace members were not found in Cargo.toml")
        # The patched crates are not in this workspace.
        (self.tree / "Cargo.toml").write_text(manifest.split("\n[patch.", 1)[0] + "\n", encoding="utf-8")
        for name in ("Cargo.lock", "rust-toolchain.toml"):
            if (root / name).is_file():
                shutil.copy(root / name, self.tree / name)

    def write(self, texts):
        """Makes the copy the original with `texts` in it."""
        for path in self.changed - set(texts):
            (self.tree / path).write_text((self.source / path).read_text(encoding="utf-8"), encoding="utf-8")
        for path, text in texts.items():
            (self.tree / path).write_text(text, encoding="utf-8")
        self.changed = set(texts)

    def cargo(self, *args, timeout=600):
        environment = os.environ | {"CARGO_TARGET_DIR": str(self.home / "build"), "CARGO_INCREMENTAL": "1", "CARGO_TERM_COLOR": "never",
                                    # A change is judged by tests, not by lints.
                                    "RUSTFLAGS": "--cap-lints warn"}
        return bounded(["cargo", *args], timeout, cwd=self.tree, env=environment)

    def test(self, *names):
        return self.cargo("test", "-j", str(self.jobs), "-p", "yebisu-input-lab", "--test", "past_faults",
                          *(("--", "--exact", *names) if names else ()))


def verdict(output, code, test):
    """CAUGHT only when the named test ran and failed itself, and its message."""
    if re.search(r"^HUNG after", output, re.M):
        return "HUNG", ""
    if "error: could not compile" in output:
        return "DID NOT COMPILE", ""
    if not re.search(r"^running 1 test$", output, re.M):
        return "DID NOT RUN", ""
    if code == 0 or f"test {test} ... FAILED" not in output:
        return "SURVIVED", ""
    message = re.search(r"panicked at [^\n]*:\n(.*?)\n(?:note:|\n)", output, re.S)
    return "CAUGHT", " ".join(message.group(1).split()) if message else ""


def run(cases, jobs):
    listed = parts()
    copy = Copy(jobs)
    clean = copy.test()
    if clean.returncode != 0:
        print(clean.stdout)
        print("INPUT_MUTATIONS the unchanged copy FAILS")
        return 1
    failures = 0
    start = time.monotonic()
    for case in cases:
        test = "past_faults::" + listed[case.fault, case.part]["check"]
        copy.write(mutated(case, copy.source))
        result = copy.test(test)
        word, why = verdict(result.stdout, result.returncode, test)
        failures += word != "CAUGHT"
        print(f"INPUT_MUTATION {case.name}: {test} {word} {why}".rstrip(), flush=True)
        if word not in ("CAUGHT", "SURVIVED"):
            print(result.stdout)
    print(f"INPUT_MUTATIONS {len(cases) - failures} of {len(cases)} caught in {time.monotonic() - start:.0f} s")
    return 1 if failures else 0


# A bar over the terminal, then a sheet, until one shows the fault.
SURFACES = ("find", "hosts")
# Each is counted by itself.
TIMINGS = ("ipad", "fast")
STATES = 8000


class Unfinished(Exception):
    """A search hung or crashed."""


def sweep(copy, timing, surface, states=STATES):
    """What this stage sees in the copy: {(surface, window, groups, fault)}, and how many searches ran."""
    out = copy.home / "sweep.json"
    out.unlink(missing_ok=True)
    program = copy.home / "build" / "release" / "sweep"
    ran = bounded([str(program), surface, "2", str(states), timing, "600", str(out)], 700, copy.jobs, cwd=copy.tree)
    done = re.search(r"(\d+) of (\d+) searches", ran.stdout)
    if ran.returncode != 0 or not done or done[1] != done[2]:
        raise Unfinished(f"the search did not finish:\n{ran.stdout[-2000:]}")
    records = json.loads(out.read_text(encoding="utf-8"))
    return {(one["surface"], one["hardware"], one["tight"], "+".join(one["groups"]), fault)
            for one in records for fault in one["faults"]}, len(records)


def build(copy, program):
    built = copy.cargo("build", "--release", "-j", str(copy.jobs), "-p", "yebisu-input-lab", "--bin", program)
    if built.returncode != 0:
        raise SystemExit(built.stdout)


def shortest(output):
    """Each fault that `explore` printed, and the steps of its shortest path."""
    found, fault, steps = {}, None, 0
    for line in output.splitlines():
        if head := re.match(r"  ([a-z]+) x\d+$", line):
            fault, steps = head[1], 0
        elif line == "  deepest":
            # An order without a fault, if the search did not end.
            break
        elif " -> " in line:
            steps += 1
        elif line.startswith("    probe"):
            found[fault] = steps
    return found


def explore(copy, search):
    """The faults one search of the lab reports: {fault: steps of a shortest path}."""
    program = copy.home / "build" / "release" / "explore"
    ran = bounded([str(program), *search.split()], 600, copy.jobs, cwd=copy.tree)
    if ran.returncode != 0 or not re.search(r" states \d+ steps \d+ ", ran.stdout):
        raise SystemExit(f"explore {search} did not finish:\n{ran.stdout[-2000:]}")
    return shortest(ran.stdout)


def spec(specs, jobs):
    copy = Copy(jobs)
    build(copy, "explore")
    failures = 0
    for one in dict.fromkeys(case.search for case in specs):
        if found := explore(copy, one):
            failures += 1
            print(f"INPUT_SPEC the unchanged copy, {one}: FAULTS {', '.join(found)}", flush=True)
    for case in specs:
        copy.write(mutated(case, copy.source))
        build(copy, "explore")
        found = explore(copy, case.search)
        seen = [f"{fault} after {found[fault]} steps" for fault in case.faults if fault in found]
        failures += not seen
        print(f"INPUT_SPEC {case.name}: " + (f"SEEN by {case.search}: {', '.join(seen)}" if seen else
              f"NOT SEEN by {case.search}, which reports {', '.join(found) or 'nothing'}"), flush=True)
    print(f"INPUT_SPECS {'FAIL' if failures else 'OK'}: {len(specs)} mistakes, {failures} failures")
    return 1 if failures else 0


def sights(shown, clean):
    """Where a changed core is seen: {timing: (surface, searches that show it, faults)}. `shown(timing, surface)` and
    `clean(timing, surface)` are what a search reports for it and for the unchanged core."""
    found = {}
    for timing in (*TIMINGS, "mac"):
        if timing not in TIMINGS and found:
            break
        for surface in SURFACES:
            # Only what the unchanged core does not show.
            new = shown(timing, surface) - clean(timing, surface)
            if new:
                found[timing] = (surface, len({one[:-1] for one in new}), sorted({fault for *_, fault in new}))
                break
    return found


def look(copy, timing, surface, states):
    """`sweep` of a changed core. One that makes the search hang is seen by that, and says so."""
    try:
        return sweep(copy, timing, surface, states)[0]
    except Unfinished:
        return {(surface, "", "", "", "unfinished")}


def search(cases, jobs, states=STATES):
    copy = Copy(jobs)
    build(copy, "sweep")
    unchanged = {}
    for timing in (*TIMINGS, "mac"):
        for surface in SURFACES:
            unchanged[timing, surface], searches = sweep(copy, timing, surface, states)
            print(f"INPUT_SEARCH the unchanged copy, {timing} {surface}: {len(unchanged[timing, surface])} faults in {searches} searches", flush=True)
    seen = {}
    for case in cases:
        copy.write(mutated(case, copy.source))
        build(copy, "sweep")
        seen[case.name] = sights(lambda *stage: look(copy, *stage, states), lambda *stage: unchanged[stage])
        where = "; ".join(f"{timing} {surface}, {count} searches ({', '.join(kinds)})" for timing, (surface, count, kinds) in seen[case.name].items())
        print(f"INPUT_SEARCH {case.name}: {'SEEN, ' + where if where else 'NOT SEEN'}", flush=True)
    for timing in (*TIMINGS, "mac"):
        names = [name for name, found in seen.items() if timing in found]
        print(f"INPUT_SEARCHES {timing}{'' if timing in TIMINGS else ' alone'}: {len(names)} of {len(cases)} seen")
    missed = [name for name, found in seen.items() if not found]
    print(f"INPUT_SEARCHES with {states} states each, not seen: {', '.join(missed) or 'none'}")
    return 0


# The mistakes that a trace alone shows. The others are mistakes of the app around the core (F02, F52, F57), take one
# letter back or bring it again as a person can (F14.1, F15, F60), or leave no letter in a wrong place. F24 keeps two
# letters for ever: the program `trace` lists them as on their way, and does not call it wrong.
TRACED = ("F01", "F03", "F04", "F10", "F10.1", "F13", "F14", "F15.1", "F15.2", "F18", "F25", "F30.1",
          "F31.1", "F33", "F38", "F40", "F41", "F42", "F43", "F49", "F53", "F55.1")


def traced(output):
    """What the program `trace` says of a run, and the call it differs from the device at."""
    lines = output.strip().splitlines() or [""]
    parted, restless = (next((line for line in lines if line.startswith(word)), "") for word in ("PARTED at call ", "NEVER QUIET from call "))
    verdict = restless if restless and lines[-1].startswith("RIGHT") else lines[-1]
    return verdict, parted.split(":")[0]


def trace(cases, jobs):
    copy = Copy(jobs)
    build(copy, "trace")
    program, clean = copy.home / "build/release/trace", copy.home / "trace-unchanged"
    shutil.copy(program, clean)
    failures = 0
    for case in cases:
        copy.write(mutated(case, copy.source))
        build(copy, "trace")
        recorded = bounded([str(program), "--past", case.name], 60).stdout.splitlines()
        lab = next((line for line in recorded if line.startswith("the lab: ")), "the lab: DID NOT RUN")
        text = copy.home / f"trace-{case.name}.txt"
        text.write_text("\n".join(line for line in recorded if line != lab) + "\n", encoding="utf-8")
        (alone, _), (fixed, parted) = (traced(bounded([str(one), str(text)], 60).stdout) for one in (program, clean))
        shown = alone.startswith(("WRONG after call ", "NEVER QUIET"))
        failures += case.name in TRACED and not shown
        print(f"INPUT_TRACE {case.name}: {'REPRODUCED' if shown else 'NOT SHOWN'}; {lab}; the trace alone: {alone}; "
              f"without the mistake: {fixed}{f' ({parted})' if parted else ''}", flush=True)
    print(f"INPUT_TRACES {'FAIL' if failures else 'OK'}: {len(cases)} cases, {failures} that have to be reproduced are not")
    return 1 if failures else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("cases", nargs="*", metavar="CASE")
    parser.add_argument("--check-anchors", action="store_true")
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--search", action="store_true")
    parser.add_argument("--spec", action="store_true")
    parser.add_argument("--trace", action="store_true")
    parser.add_argument("--states", type=int, default=STATES)
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args(argv)
    found = problems()
    if found:
        print("\n".join(found), file=sys.stderr)
        return 1
    if args.check_anchors:
        print(f"{len(CASES)} cases and {len(SPECS)} mistakes: every core fault has a case, every anchor is unique, every test exists")
        return 0
    if args.spec:
        specs = [case for case in SPECS if not args.cases or case.name in args.cases]
        if len(specs) < len(set(args.cases)):
            parser.error("no such mistake")
        return spec(specs, args.jobs)
    names = set(args.cases)
    chosen = [case for case in CASES if not names or {case.name, case.fault} & names]
    unknown = names - {name for case in chosen for name in (case.name, case.fault)}
    if unknown:
        parser.error(f"no such case: {', '.join(sorted(unknown))}")
    if args.list:
        listed = parts()
        for case in chosen:
            print(case.name, listed[case.fault, case.part]["check"])
        return 0
    if args.search:
        return search(chosen, args.jobs, args.states)
    return (trace if args.trace else run)(chosen, args.jobs)


if __name__ == "__main__":
    sys.exit(main())
