#!/usr/bin/env python3
"""End-to-end test of yebisu-bell with a real Claude Code in a real Herdr.

    YEBISU_E2E_BELL=target/release/yebisu-bell YEBISU_E2E_HERDR=/path/to/herdr \\
    YEBISU_E2E_CLAUDE=/path/to/claude python3 scripts/bell/e2e.py --questions 120

A mock model makes Claude Code ask; a pretended iPhone gets the pushes from a
fake Apple and answers. The result that comes back to the model says what the
agent really received. Everything runs in one temporary directory without
network, credentials or the owner's files. Linux only: the isolation needs
namespaces, and either root or permission to make user namespaces.

Exit code 0: no answer was wrong and every check passed. 1: something failed.
2: the test could not run.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import traceback
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from e2e_lab import isolate, results  # noqa: E402
from e2e_lab.cases import Trial  # noqa: E402
from e2e_lab.host import Claude, Host, copy_program  # noqa: E402

PROGRAMS = {"claude": "YEBISU_E2E_CLAUDE", "herdr": "YEBISU_E2E_HERDR", "bell": "YEBISU_E2E_BELL"}
CASES = ("kinds", "measured", "identical", "terminal", "race", "panes", "parallel", "stopped", "present", "plain", "uninstalled")


def arguments(line: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--questions", type=int, default=100, help="questions of the case `measured` (default 100)")
    parser.add_argument("--rounds", type=int, default=10, help="rounds of the other repeated cases (default 10)")
    parser.add_argument("--cases", default=",".join(CASES), help="comma-separated, of: " + ", ".join(CASES))
    parser.add_argument("--seed", type=int, default=None, help="chooses the answers; printed when left out")
    parser.add_argument("--directory", type=Path, help="where to make the temporary directory")
    parser.add_argument("--keep", action="store_true", help="keep the directory also after a good run")
    parser.add_argument("--results", type=Path, help="write the page docs/bell-test-results.md to this file")
    parser.add_argument("--trial", action="append", default=[], metavar="NAME=FILE",
                        help="adds to that page a run of yebisu-bell-trial, from its --json FILE")
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    options = parser.parse_args(line)
    if any("=" not in run for run in options.trial):
        parser.error("--trial needs NAME=FILE")
    options.cases = [case for case in options.cases.split(",") if case]
    unknown = set(options.cases) - set(CASES)
    if unknown:
        parser.error(f"unknown case {sorted(unknown)[0]}")
    if options.questions < 0 or options.rounds < 1:
        parser.error("--questions must be 0 or more, --rounds 1 or more")
    return options


def outside(options: argparse.Namespace) -> int:
    """Finds the programs, makes the directory, and starts this file again inside."""
    if not sys.platform.startswith("linux"):
        print("e2e: this test needs Linux namespaces", file=sys.stderr)
        return 2
    programs = {}
    for name, variable in PROGRAMS.items():
        path = Path(os.environ.get(variable, "")).expanduser()
        if not os.environ.get(variable) or not os.access(path, os.X_OK):
            print(f"e2e: set {variable} to the program `{name}`", file=sys.stderr)
            return 2
        programs[name] = path.resolve()
    seed = options.seed if options.seed is not None else secrets.randbelow(1_000_000)
    run = Path(tempfile.mkdtemp(prefix="yebisu-bell-e2e-", dir=options.directory))
    print(f"directory {run}, seed {seed}", flush=True)
    code = isolate.start(run, HERE, programs, [
        "--questions", str(options.questions), "--rounds", str(options.rounds),
        "--cases", ",".join(options.cases), "--seed", str(seed)])
    found = run / "out" / "result.json"
    if not found.exists():
        print(f"e2e: no result; the logs are in {run / 'out'}", file=sys.stderr)
        return 2
    said = json.loads(found.read_text())
    if options.results:
        named = (run.split("=", 1) for run in options.trial)
        trials = {name: json.loads(Path(file).read_text()) for name, file in named}
        options.results.write_text(results.page(about(options, seed, said["versions"]), said["result"], trials))
    if code == 0 and not options.keep:
        shutil.rmtree(run)
    return code


def checkout() -> str:
    """The commit of this checkout; the program may be older when it was not built again."""
    done = subprocess.run(["git", "-C", str(HERE), "describe", "--always", "--dirty=, changed", "--exclude=*"],
                          capture_output=True, text=True, check=False)
    return done.stdout.strip() or "unknown"


def about(options: argparse.Namespace, seed: int, versions: dict[str, str]) -> dict[str, object]:
    return {
        "date": datetime.datetime.now(datetime.timezone.utc).date().isoformat(),
        "versions": {**versions, "Commit of the scripts": checkout()},
        "commands": [
            "cargo build --locked --release -p yebisu-bell",
            "YEBISU_E2E_BELL=target/release/yebisu-bell YEBISU_E2E_HERDR=/path/to/herdr \\",
            "YEBISU_E2E_CLAUDE=/path/to/claude python3 scripts/bell/e2e.py \\",
            f"  --questions {options.questions} --rounds {options.rounds} --seed {seed} \\",
            "  --results docs/bell-test-results.md"],
    }


def inside(options: argparse.Namespace) -> int:
    root = Path(isolate.INSIDE)
    isolate.loopback_up()
    copy_program(root / "bin" / "bell", root)
    host = Host(root)
    try:
        versions = {"Claude Code": host.version("claude"), "Herdr": host.version("herdr"),
                    "yebisu-bell": host.version("yebisu-bell"), "Linux": os.uname().release}
        print(json.dumps(versions), flush=True)
        trial = play(host, options)
        # What nobody may find in files that are not the question's own.
        written = "".join(path.read_text() for path in (host.state / "record").glob("*.jsonl"))
        written += (host.out / "serve.log").read_text(errors="replace")
        leaks = [word for word in ("run-", "echo ", "データベース", "計画", "git status") if word in written]
        trial.check("privacy", "no question or answer in the record or the log", not leaks, ", ".join(leaks))
        phone = {"faults": host.phone.faults, "refused": host.apple.refused, "pushes": host.apple.accepted,
                 "foreign": host.model.foreign}
        result = results.summary(trial.rows, trial.late, trial.checks, phone, host.record())
        result["times"]["look"] = results.spread(list(host.herdr.looks)) if host.herdr else None
        # Others may compile on the same machine; that shows in the times.
        versions["Machine"] = f"{os.cpu_count()} processors, load {os.getloadavg()[1]:.1f} over the last 5 minutes"
        (host.out / "result.json").write_text(json.dumps({"versions": versions, "result": result}, ensure_ascii=False))
        shorter = {key: len(value) if isinstance(value, list) else value for key, value in result.items()}
        print(json.dumps(shorter, ensure_ascii=False, indent=1))
        for name in ("wrong", "unanswered", "not_applied", "late_accepted", "failed_checks"):
            for one in result[name][:5]:
                print(f"{name}: {json.dumps(one, ensure_ascii=False)}")
        for fault in (*host.phone.faults[:5], *result["missing_lines"][:5]):
            print(f"fault: {fault}")
        return 0 if results.is_good(result) else 1
    except Exception:  # noqa: BLE001 - say where, then clean up
        traceback.print_exc()
        return 2
    finally:
        host.close()


def play(host: Host, options: argparse.Namespace) -> Trial:
    trial, cases = Trial(host, options.seed), options.cases
    host.folder("first")
    host.configure()
    host.start()
    host.pair()
    trial.installed()
    one = Claude(host, "one")

    def run(name: str, *steps: object) -> None:
        if name in cases:
            print(f"{name} ...", flush=True)
            for step in steps:
                step()  # type: ignore[operator]
            host.phone.report()

    run("kinds", lambda: trial.kinds(one))
    run("measured", lambda: trial.measured(one, options.questions))
    run("identical", lambda: trial.identical(one, 2 * options.rounds))
    run("terminal", lambda: trial.terminal_first(one, options.rounds))
    run("race", lambda: trial.race(one, 2 * options.rounds))
    run("panes", lambda: trial.two_panes(Claude(host, "left"), Claude(host, "right"), options.rounds))
    run("parallel", lambda: trial.at_once(one, options.rounds))
    run("stopped", lambda: trial.stopped(one, 15), lambda: trial.stopped(one, 9), lambda: trial.restarted(one))
    run("present", lambda: trial.present(one, 3))
    run("plain", lambda: trial.without_herdr(4))
    run("uninstalled", lambda: trial.uninstalled(one))
    return trial


if __name__ == "__main__":
    chosen = arguments()
    sys.exit(inside(chosen) if chosen.inside else outside(chosen))
