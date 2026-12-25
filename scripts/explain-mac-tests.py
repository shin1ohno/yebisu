#!/usr/bin/env python3
"""After a failed `just test` on macOS, say what its log could not.

libtest prints why a test failed only when its whole process ends. So one crash hides
every failure text and every test after it, and `cargo test` starts no later binary.
From the log that scripts/guarded.py keeps this

1. prints the crashed thread of every new crash report of a test binary and keeps the
   reports (scripts/ios/crash_reports.py);
2. runs each failed test again alone, and one that passes alone in eight processes at
   once: a test that needs a fast computer fails there and says why;
3. after a crash, runs the tests that never ran, one process for each top module, and
   the test binaries that cargo did not reach.

It decides nothing: the job has failed already and stays so. Each part has its own time
limit, and what did not fit is named.

Usage: python3 scripts/explain-mac-tests.py
"""
import ast
import importlib.util
from itertools import groupby
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("crash_reports", ROOT / "scripts/ios/crash_reports.py")
crash_reports = importlib.util.module_from_spec(spec)
spec.loader.exec_module(crash_reports)

LOG = ROOT / "target/disk.log"
OUT = ROOT / "target/mac-tests"
AGAIN, REST = 5 * 60, 9 * 60  # Seconds for part 2 and for part 3.
ALONE, GROUP = 90, 240  # Seconds for one test, and for one group of them.
COPIES = 8
LINES = 120  # Printed of one output; all of it is in OUT.

# The guard writes its probe when it is due, also in the middle of a line.
PROBE = re.compile(r"disk (\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d{4}) free_bytes=[^\n]*\n")
COMMAND = re.compile(r"^COMMAND (\[.*\])\n", re.M)
RUNNING = re.compile(r"^ +Running .*\((target/[^)\s]+)\)$", re.M)
TOTAL = re.compile(r"^running (\d+) tests?$", re.M)
TEST = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. ", re.M)
RESULT = re.compile(r"^(ok|FAILED|ignored)\b", re.M)
SUMMARY = re.compile(r"^test result: \S+ (\d+) passed; (\d+) failed; (\d+) ignored;", re.M)


def results(output):
    """{test: ok|FAILED|ignored}. A single thread prints the name first, so what the test writes
    can come before its result. A test may run its own binary again, whose lines are here too."""
    found, lines = {}, list(TEST.finditer(output))
    for line, end in zip(lines, [line.start() for line in lines[1:]] + [len(output)]):
        result = RESULT.search(output[line.end():end])
        if result and found.get(line[1]) != "FAILED":
            found[line[1]] = result[1]
    return found


def finished(output):
    """Whether the binary counted all its tests at the end, as one that crashed did not."""
    total = TOTAL.search(output)
    return total is not None and any(sum(map(int, line)) == int(total[1]) for line in SUMMARY.findall(output))


def read_log(text):
    """(start in epoch seconds, [(binary, its output)]) of the last `cargo test`, or None if it passed."""
    commands = list(COMMAND.finditer(text))
    ends = [match.start() for match in commands[1:]] + [len(text)]
    for match, end in reversed(list(zip(commands, ends))):
        if ast.literal_eval(match[1])[:2] != ["cargo", "test"]:
            continue
        output = PROBE.sub("", text[match.end():end])
        if re.search(r"^EXIT 0$", output, re.M):
            return None
        stamps = PROBE.findall(text[:match.start()])
        started = time.mktime(time.strptime(stamps[-1][:19], "%Y-%m-%dT%H:%M:%S")) if stamps else 0
        found = list(RUNNING.finditer(output))
        stops = [match.start() for match in found[1:]] + [len(output)]
        return started, [(one[1], output[one.end():stop]) for one, stop in zip(found, stops)]
    return None


def groups(names):
    """The tests in runs of one top module each: a process for each, so a crash ends only one."""
    return [(top, list(tests)) for top, tests in groupby(names, key=lambda name: name.split("::", 1)[0])]


def binaries():
    """{test binary: the folder cargo runs it in}. Everything is built; the guard's rule holds all the same."""
    command = ["cargo", "test", "--locked", "--workspace", "--no-run", "--message-format=json"]
    try:
        lines = subprocess.run([sys.executable, str(ROOT / "scripts/guarded.py"), *command], cwd=ROOT,
                               stdout=subprocess.PIPE, text=True, timeout=90).stdout.splitlines()
    except subprocess.TimeoutExpired:
        # The binaries of the log are known without it.
        print("cargo did not name the test binaries in time: those it did not reach stay out", flush=True)
        return {}
    found = {}
    for line in lines:
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if isinstance(message, dict) and message.get("executable") and message.get("profile", {}).get("test"):
            found[os.path.relpath(message["executable"], ROOT)] = Path(message["manifest_path"]).parent
    return found


class Runner:
    """Runs one test binary; every output is a file in `out`."""

    def __init__(self, binary, folder, out=OUT):
        self.binary, self.folder, self.out, self.count = str(binary), folder, out, 0

    def start(self, arguments):
        self.count += 1
        path = self.out / f"{Path(self.binary).name}-{self.count:03}.txt"
        with path.open("wb") as output:
            process = subprocess.Popen([self.binary, *arguments], cwd=self.folder, stdin=subprocess.DEVNULL,
                                       stdout=output, stderr=subprocess.STDOUT, start_new_session=True,
                                       env={**os.environ, "RUST_BACKTRACE": "1"})
        return process, path

    def end(self, process, path, limit):
        """(exit status or None at the time limit, output). A file, not a pipe: what a test left running
        would keep a pipe open."""
        try:
            status = process.wait(timeout=max(limit, 1))
        except subprocess.TimeoutExpired:
            status = None
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()
        return status, path.read_text(errors="replace")

    def run(self, arguments, limit):
        return self.end(*self.start(arguments), limit)

    def names(self):
        return re.findall(r"^(\S+): test$", self.run(["--list"], ALONE)[1], re.M)


def ended(status):
    if status is None:
        return "did not end in time"
    return f"crashed ({signal.Signals(-status).name})" if status < 0 else "passed" if status == 0 else "failed"


def show(title, output):
    lines = output.splitlines()
    print(f"::group::{title}")
    if len(lines) > LINES:
        print(f"[{len(lines) - LINES} lines before these are in the artifact]")
    # A line of a test's output is no command to the runner.
    print("\n".join(line.replace("::", ": :", 1) if line.lstrip().startswith("::") else line
                    for line in lines[-LINES:]))
    print("::endgroup::", flush=True)


class Reports:
    """The crash reports written since `since`, each printed once."""

    def __init__(self, since, out=OUT, source=crash_reports.REPORTS):
        self.since, self.out, self.source, self.seen = since, out / "crash-reports", source, set()

    def show(self, expected=0, patience=20):
        """macOS writes a report some seconds after the crash: waits for `expected` new ones."""
        deadline = time.monotonic() + patience
        while True:
            copied = crash_reports.copy_since(self.since, self.out, self.source)
            new = [name for name in copied if name not in self.seen and name.startswith("yebisu")]
            if len(new) >= expected or time.monotonic() >= deadline:
                break
            time.sleep(1)
        for name in new:
            self.seen.add(name)
            show(f"Crash report {name}", "\n".join(crash_reports.crashed_thread(self.out / name)))
        if len(new) < expected:
            print(f"No crash report in {self.source} for the crash", flush=True)


def again(runner, test, reports, limit):
    """Runs a failed test alone, then beside itself, until it says why; returns a line for the summary."""
    status, output = runner.run(["--exact", test, "--nocapture"], min(limit, ALONE))
    show(f"{test}: alone it {ended(status)}", output)
    if status != 0:
        if status is not None and status < 0:
            reports.show(1)
        return f"alone it {ended(status)}"
    copies = [runner.start(["--exact", test, "--nocapture"]) for _ in range(COPIES)]
    deadline = time.monotonic() + min(limit, ALONE)
    bad = [(status, output) for status, output in
           [runner.end(*copy, deadline - time.monotonic()) for copy in copies] if status != 0]
    if bad:
        show(f"{test}: one of {COPIES} at once {ended(bad[0][0])}", bad[0][1])
    return f"alone it passed; of {COPIES} at once {len(bad)} did not"


def rest(runner, names, reports, deadline):
    """Runs tests that never ran; {test: failed|crashed ...} and the tests that did not fit."""
    bad, left = {}, []
    for top, tests in groups(names):
        one_by_one = False
        while tests:
            limit = min(deadline - time.monotonic(), GROUP)
            if limit < 5:
                left += tests
                break
            status, output = runner.run([*(["--test-threads=1"] if one_by_one else []), "--exact", *tests], limit)
            done = results(output)
            failed = [name for name, result in done.items() if result == "FAILED"]
            bad.update((name, "failed") for name in failed)
            tests = [name for name in tests if name not in done]
            whole = finished(output)
            print(f"{top}: {len(done)} ran, {len(failed)} failed" + ("" if whole else f", then it {ended(status)}"), flush=True)
            if whole:
                if failed:
                    show(f"{top}: why they failed", output[output.find("\nfailures:\n"):])
                break
            if status is not None and status < 0:
                reports.show(1)
            # One thread names the test that ends the process: the first without a result.
            if one_by_one and tests:
                show(f"{tests[0]}: it {ended(status)}", output)
                bad[tests.pop(0)] = ended(status)
            # A group that only took too long goes on as it was.
            one_by_one |= status is not None or not done
    return bad, left


def explain(text, find_binaries=binaries, root=ROOT, out=OUT, source=crash_reports.REPORTS):
    ran = read_log(text)
    if ran is None:
        print("The log has no failed cargo test: the Rust tests are not what failed")
        return {}
    started, sections = ran
    if not sections:
        print("cargo test failed before it ran a test")
        return {}
    out.mkdir(parents=True, exist_ok=True)
    reports, folders, summary = Reports(started, out, source), find_binaries(), {}
    unfinished = [binary for binary, output in sections if not finished(output)]
    reports.show(len(unfinished))
    runners = {binary: Runner(root / binary, folders.get(binary, root / "crates/yebisu"), out)
               for binary in [*(binary for binary, _ in sections), *folders]}
    deadline = time.monotonic() + AGAIN
    for binary, output in sections:
        for test in [name for name, result in results(output).items() if result == "FAILED"]:
            limit = deadline - time.monotonic()
            summary[test] = again(runners[binary], test, reports, limit) if limit > 5 else "no time to run it again"
    deadline, left = time.monotonic() + REST, []
    for binary, output in sections:
        if binary in unfinished:
            done = results(output)
            never = [name for name in runners[binary].names() if name not in done]
            print(f"{binary} ended early: {len(never)} tests have no result; they run now", flush=True)
            bad, late = rest(runners[binary], never, reports, deadline)
            summary.update(bad)
            left += late
    # cargo stops at the first binary that fails.
    for binary in [binary for binary in folders if binary not in dict(sections)]:
        bad, late = rest(runners[binary], runners[binary].names(), reports, deadline)
        summary.update(bad)
        left += late
    print("\nWhat failed, and how it ends when it runs again:")
    for test, what in summary.items():
        print(f"  {test}: {what}")
    if left:
        print(f"No time for {len(left)} tests of: {', '.join(dict(groups(left)))}")
    return summary


if __name__ == "__main__":
    explain(LOG.read_text(errors="replace"))
