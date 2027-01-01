#!/usr/bin/env python3
"""The proven resends of one CI job, and their limit (issue #142 stage 4, Owner decision 5).

The UI tests send an input once more only when the app's own receipts prove it was lost, and
log each such resend as one `QA-RESEND {json}` line (QAAx.resend); sim_ready.run_test logs a whole
`xcodebuild test` that it sent once more the same way. Every hosted check script
appends one line per run to a ledger under target/ (`append`), also with zero resends; the
job's last step (`judge`, `if: always()`) totals the ledger and fails the job as
"Simulator input unstable" when there are more than LIMIT. A missing ledger fails too: no
check ran, so nothing proves the job's inputs.

The ledger also keeps the `QA-IDLE-STUCK {json}` lines of QAIdleGuard.swift (class C-anim): one per app
process whose animation count XCTest never saw return to zero. A job fails above STUCK_LIMIT of them, or
when every one of its two or more check runs has one (layout-smoke has too few launches to pass the limit).
UIKit's fault caught at most 2 processes in any of 15 edit-menu jobs (6 of 464 launches, 2026-12-20 to
12-24); an animation of the app's own that runs on every screen is caught in every process that gets an
event after its launch. One that runs on a single screen may stay a warning.

    resend_budget.py judge target/sim-resends.jsonl
"""
import json
from pathlib import Path
import subprocess
import sys

LIMIT = 3
STUCK_LIMIT = 3
LEDGER = "target/sim-resends.jsonl"
MARK = "QA-RESEND "
STUCK_MARK = "QA-IDLE-STUCK "
# The kinds sim_ready.run_test sends itself: a whole `xcodebuild test` that ran no test. The UI tests never log them.
RUN_RETRIES = ("destination-retry", "runner-retry")


def parse(text, mark=MARK):
    """The records in xcodebuild output: the JSON after each `mark`, by default the resends."""
    found = []
    for line in (text or "").splitlines():
        at = line.find(mark)
        if at < 0:
            continue
        try:
            record = json.loads(line[at + len(mark):])
        except ValueError:
            record = {"kind": "unparsed", "line": line[at:][:200]}
        found.append(record if isinstance(record, dict) else {"kind": "unparsed", "line": line[at:][:200]})
    return found


def append(ledger, check, resends, stuck=()):
    """Adds the line of one check run (`check`, its resends and stuck animation counts) to the job's ledger."""
    ledger = Path(ledger)
    ledger.parent.mkdir(parents=True, exist_ok=True)
    with ledger.open("a") as file:
        file.write(json.dumps({"check": check, "count": len(resends), "resends": resends, "stuck": list(stuck)}, sort_keys=True) + "\n")


def record(check, output, ledger=None):
    """Appends `check`'s resends, parsed from its xcodebuild output, to the job ledger under the
    repository's target/ (also with none: the line shows the check ran). Returns the resends."""
    resends = parse(output)
    stuck = parse(output, STUCK_MARK)
    append(ledger or Path(__file__).resolve().parents[2] / LEDGER, check, resends, stuck)
    print(f"QA-RESEND ledger: {check} {len(resends)} proven resend(s)", flush=True)
    if stuck:
        print(f"QA-IDLE ledger: {check} {len(stuck)} app process(es) with a stuck animation count (class C-anim): "
              f"{[entry.get('pid') for entry in stuck]}", flush=True)
    return resends


def run_tee(command, **kwargs):
    """subprocess.run(command, check=True) for a check that streams its output: prints each line as it
    comes and returns (returncode, the whole output) so the resend lines can be parsed after."""
    lines = []
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **kwargs) as process:
        for line in process.stdout:
            print(line, end="", flush=True)
            lines.append(line)
    return process.returncode, "".join(lines)


def judge(ledger, limit=LIMIT):
    """(exit code, message) for the job: 1 when the ledger is missing, or holds more than `limit` resends,
    more than STUCK_LIMIT stuck animation counts, or one in each of several check runs."""
    ledger = Path(ledger)
    if not ledger.is_file():
        return 1, f"Simulator input unstable: no resend ledger at {ledger}; no check recorded its inputs"
    rows = [json.loads(line) for line in ledger.read_text().splitlines() if line.strip()]
    if not rows:
        return 1, f"Simulator input unstable: the resend ledger {ledger} is empty"
    total = sum(row.get("count", 0) for row in rows)
    listing = [f"{row['check']}: {r.get('kind')} {r.get('id', '')}".strip() for row in rows for r in row.get("resends", [])]
    stuck = [f"{row['check']}: {r.get('pid')}" for row in rows for r in row.get("stuck", [])]
    if len(stuck) > STUCK_LIMIT or (len(rows) > 1 and all(row.get("stuck") for row in rows)):
        return 1, (f"App animation never ends: XCTest's animation count got stuck in {len(stuck)} app processes of this job, "
                   f"in {sum(bool(row.get('stuck')) for row in rows)} of {len(rows)} check runs (limit {STUCK_LIMIT} "
                   f"processes, and not every run): {stuck}")
    if total > limit:
        return 1, f"Simulator input unstable: {total} proven resends in this job (limit {limit}): {listing}"
    return 0, f"Simulator input resends in this job: {total} (limit {limit}) from {len(rows)} check runs: {listing}"


def warnings(ledger):
    """One GitHub warning per `xcodebuild test` that was sent once more and per app process whose animation
    count got stuck (class C-anim), so that a green job shows them."""
    ledger = Path(ledger)
    rows = [json.loads(line) for line in ledger.read_text().splitlines() if line.strip()] if ledger.is_file() else []
    return [f"::warning title={r['kind']}::{row['check']}: {r.get('reason', '')}"
            for row in rows for r in row.get("resends", []) if r.get("kind") in RUN_RETRIES] + [
            f"::warning title=idle-stuck::{row['check']}: XCTest heard of no end to the animations of app process "
            f"{r.get('pid', '?')} (class C-anim); its later waits were cut short" for row in rows for r in row.get("stuck", [])]


def main(argv):
    if len(argv) != 3 or argv[1] != "judge":
        raise SystemExit("usage: resend_budget.py judge <ledger>")
    code, message = judge(argv[2])
    print("\n".join([message, *warnings(argv[2])]), flush=True)
    return code


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
