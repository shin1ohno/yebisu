#!/usr/bin/env python3
"""Take a session's results from the iPad into the repository.

    python3 scripts/device_check/ingest.py target/device-check/<session>

`just ipad-session-results` copies the folder. This checks that the results
belong to a device, to a known commit and to the inventory, adds what only the
Mac can settle (mac_checks.py, from mac.json beside them) and what the prepared
host saw (host_checks.py), and writes
device-check/results/<start time>-<commit>.json without the event record, which
stays in target/. A session that is not finished yet can be taken in too; its
file is replaced when it comes again.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import host_checks  # noqa: E402
import inventory  # noqa: E402
import mac_checks  # noqa: E402

RESULTS = inventory.ROOT / "device-check" / "results"
STATUSES = {"pass", "fail", "not_observed", "not_possible"}
MODEL = re.compile(r"(iPad|i?Mac(mini|Pro|Studio|BookPro|BookAir)?)\d+,\d+\Z")
# The session's directory on the iPad, which the app names by its start in UTC.
START = re.compile(r"(\d{4})(\d\d)(\d\d)T(\d\d)(\d\d)(\d\d)Z\Z")


class IngestError(Exception):
    pass


def check(results, known, commit_exists):
    """The results as they are kept, or an error that says what is wrong."""
    build = results["build"]
    if build["environment"] not in ("device", "mac"):
        raise IngestError(f"results from {build['environment']} prove nothing about a device")
    if build["commit"].endswith("-dirty"):
        raise IngestError("the build had uncommitted changes, so its results belong to no commit")
    if not commit_exists(build["commit"]):
        raise IngestError(f"commit {build['commit']} is not in this repository")
    if not MODEL.match(build["model"]):
        raise IngestError(f"{build['model']!r} is not a model name; a device name must not be stored")
    start = START.match(results["session"])
    if not start:
        raise IngestError(f"{results['session']!r} is not the start time of a session")
    unknown = sorted({item["item"] for item in results["items"]} - set(known))
    if unknown:
        raise IngestError(f"unknown items: {', '.join(unknown[:5])}")
    wrong = [item["item"] for item in results["items"] if item["status"] not in STATUSES]
    if wrong:
        raise IngestError(f"unknown status for {wrong[0]}")
    keep = ("build", "session", "catalog", "finished", "items", "claims")
    year, month, day, hour, minute, second = start.groups()
    return {"date": f"{year}-{month}-{day}T{hour}:{minute}:{second}Z",
            **{key: results[key] for key in keep}}


def with_the_mac(results, events, mac, host=()):
    """The results with the items that the Mac settles, and those of the prepared host
    (`host`). The app settles none of them: one that it names too would count twice. An
    iPad's session has an install on record; from the owner's Mac come the runs of
    `just mac`, without a session."""
    if results["build"]["environment"] == "mac":
        settled = mac_checks.settle_mac(mac) if "runs" in mac else []
    else:
        settled = [*mac_checks.settle(results, events, mac), *host]
    twice = sorted({one["item"] for one in settled} & {one["item"] for one in results["items"]})
    if twice:
        raise IngestError(f"the app and the Mac both settle {twice[0]}")
    return {**results, "items": [*results["items"], *settled]}


def read_events(path):
    lines = path.read_text(encoding="utf-8").splitlines() if path.is_file() else []
    return [json.loads(line) for line in lines if line.strip()]


def read_mac(path):
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}


def file_name(kept):
    return f"{kept['session']}-{kept['build']['commit'][:7]}.json"


def in_repository(commit):
    return subprocess.run(["git", "cat-file", "-e", f"{commit}^{{commit}}"], cwd=inventory.ROOT,
                          capture_output=True).returncode == 0


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("session", type=Path)
    options = parser.parse_args(arguments)
    results = json.loads((options.session / "results.json").read_text(encoding="utf-8"))
    try:
        if results["build"]["environment"] in ("device", "mac"):
            results = with_the_mac(results, read_events(options.session / "events.jsonl"),
                                   read_mac(options.session / "mac.json"),
                                   host_checks.settle(options.session, read_mac))
        kept = check(results, inventory.items(inventory.load()), in_repository)
    except IngestError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    target = RESULTS / file_name(kept)
    RESULTS.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(kept, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    counts = {status: sum(item["status"] == status for item in kept["items"]) for status in sorted(STATUSES)}
    print(f"{target.relative_to(inventory.ROOT)}: {counts}{'' if kept['finished'] else ', not finished yet'}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
