#!/usr/bin/env python3
"""Plays a suite of typing scenarios on real UIKit, in a fresh iPad Simulator, against one installed build of the app.

    run.py --app YEBISU.app --build old --suite suites/public.json --out DIR [--only PART,...] [--minutes 38]

Leaves in DIR: results.json (table.py makes the table of it), host.jsonl (every byte that arrived), screenshots of what
did not pass, and the logs. docs/input-real-uikit.md has the whole picture. Exit 0: the suite was played, whatever the
verdicts; the table is the result. Exit 1: nothing could be played, or the file is wrong.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from bench import Bench, BenchError, say  # noqa: E402
import callbacks  # noqa: E402
from fixture_host import Log, Machine, check_tools  # noqa: E402
from herdr1_host import Herdr1Machine  # noqa: E402
import play  # noqa: E402
from sshd import SshdError  # noqa: E402
import suite as suites  # noqa: E402


def chosen(scenarios, only):
    parts = [part for part in only.split(",") if part]
    found = [entry for entry in scenarios if not parts or any(part in entry["id"] for part in parts)]
    return sorted(found, key=lambda entry: not suites.by_touch(entry))


class Report:
    """results.json, written after every scenario: a job that is cut off still leaves what it has."""

    def __init__(self, path, head):
        self.path = path
        self.body = {**head, "scenarios": []}

    def add(self, result):
        self.body["scenarios"].append(result)
        self.write()

    def write(self):
        self.path.write_text(json.dumps(self.body, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")


def never_started(results):
    """Whether the last three scenarios did not get past the launch: the next one would not either."""
    return len(results) >= 3 and all(result["verdict"] == "blocked" and result["at"] == "launch"
                                     for result in results[-3:])


TRIES = 5  # Two that count, and up to three that the machine was too slow for.


def longest_press(scenario):
    """For how many ms a key of this scenario can be down. What is over that is the machine's doing."""
    steps = [step for step in scenario["steps"] if isinstance(step, str)]
    if not any(step.startswith("press:") for step in steps):
        return 400
    waits = sum(int(step.partition(":")[2]) for step in steps if step.startswith("wait:"))
    return 1000 + 2 * waits


def play_one(bench, machines, log, scenario, trace):
    """The scenario's result. One that did not pass is played once more: a stall of a shared machine must not look
    like a fault of the app, and a fault that comes only sometimes must not look like none."""
    tries, slow = [], []
    for number in range(1, TRIES + 1):
        result = play.play(bench, machines, log, scenario)
        with trace.open("a", encoding="utf-8") as stream:
            for entry in sorted([*log.entries, *log.notes], key=lambda entry: entry["t"]):
                stream.write(json.dumps({"scenario": scenario["id"], "try": number, **entry}) + "\n")
        kept = bench.callbacks(f"{scenario['id']}-{number}")
        lines = callbacks.read(kept) if kept else []
        result["marked"] = callbacks.marked_at(lines)
        result["wrong_answers"] = callbacks.misrouted(lines)
        busy = callbacks.held_long(lines, longest_press(scenario))
        say(f"{result['verdict'].upper():7} {scenario['id']} ({result['seconds']} s)", *result["problems"], *busy)
        if result["verdict"] == "pass":
            tries.append(result)
            break
        bench.keep_screen(f"{scenario['id']}-{number}")
        if result["verdict"] == "fail" and busy:
            # Nobody typed that: UIKit repeated a letter that the machine could not lift in time.
            slow.append({**result, "verdict": "blocked", "problems": ["the machine was too slow: " + ", ".join(busy)]})
            continue
        tries.append(result)
        if len(tries) == 2:
            break
    if not tries:
        return slow[-1]
    first, last = tries[0], tries[-1]
    if len(tries) == 1 or {first["verdict"], last["verdict"]} == {"fail"}:
        return first
    if first["verdict"] == "blocked":
        return last
    if last["verdict"] == "blocked":
        return first
    return {**first, "verdict": "unstable", "again": {key: last[key] for key in ("verdict", "arrived", "fields")}}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--app", type=Path, required=True, help="the .app bundle of a test build for the Simulator")
    parser.add_argument("--build", required=True, help="the name of this build in the table: old, new")
    parser.add_argument("--commit", default="", help="the commit the bundle was built from")
    parser.add_argument("--suite", type=Path, required=True)
    parser.add_argument("--only", default="", help="play only scenarios with one of these in their id")
    parser.add_argument("--minutes", type=float, default=38, help="start no scenario after this long")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    deadline = time.monotonic() + args.minutes * 60
    try:
        suite = suites.load(args.suite)
    except suites.SuiteError as error:
        print(f"{args.suite} cannot be run:\n{error}", file=sys.stderr)
        return 1
    scenarios = chosen(suite["scenarios"], args.only)
    if not scenarios or not (args.app / "Info.plist").is_file():
        print("no scenario is chosen" if not scenarios else f"{args.app} is no app bundle", file=sys.stderr)
        return 1
    if missing := check_tools():
        print(f"missing: {', '.join(missing)}", file=sys.stderr)
        return 1
    out = args.out.resolve()
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    report = Report(out / "results.json", {
        "format": 1, "build": args.build, "commit": args.commit, "suite": suite["name"],
        "run": os.environ.get("GITHUB_RUN_ID"), "error": None})
    report.write()
    bench, log, machines = Bench(out), Log(), {}
    try:
        bench.build()
        for role, made, name in (("herdr2", Machine, "one"), ("herdr1", Herdr1Machine, "one"),
                                 ("other", Machine, "two")):
            machines[role] = made(f"qa-{name}", play.SPACES[name], log)
        bench.boot(args.app)
        report.body["runtime"] = bench.runtime
        bench.serve()
        for number, scenario in enumerate(scenarios):
            if time.monotonic() > deadline:
                report.body["error"] = f"out of time: {len(scenarios) - number} of {len(scenarios)} not played"
                break
            report.add(play_one(bench, machines, log, scenario, out / "host.jsonl"))
            if never_started(report.body["scenarios"]):
                raise BenchError("the app did not get ready for three scenarios in a row")
    except (BenchError, SshdError, subprocess.CalledProcessError, OSError) as error:
        report.body["error"] = f"{type(error).__name__}: {error}"
    finally:
        report.body["pauses"] = bench.pauses()
        report.write()
        (out / "commands.json").write_text(json.dumps(
            {role: machine.commands for role, machine in machines.items()}, indent=1) + "\n")
        for role, machine in machines.items():
            shutil.copy(machine.work / "sshd.log", out / f"{role}-sshd.log")
            machine.close()
        bench.close()
    if report.body["error"]:
        say("ERROR", report.body["error"])
    return 0 if report.body["scenarios"] else 1


if __name__ == "__main__":
    sys.exit(main())
