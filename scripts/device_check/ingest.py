#!/usr/bin/env python3
"""Take a session's results from the iPad into the repository.

    python3 scripts/device_check/ingest.py target/device-check/<session>

`just ipad-session-results` copies the folder. This checks that the results
belong to a device, to a known commit and to the inventory, and writes
device-check/results/<finished>-<commit>.json without the event record, which
stays in target/ and is what scripts/device_check/replay.py reads.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import inventory  # noqa: E402

RESULTS = inventory.ROOT / "device-check" / "results"
STATUSES = {"pass", "fail", "not_observed", "not_possible"}
MODEL = re.compile(r"(iPad|Mac)\d+,\d+\Z")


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
    unknown = sorted({item["item"] for item in results["items"]} - set(known))
    if unknown:
        raise IngestError(f"unknown items: {', '.join(unknown[:5])}")
    wrong = [item["item"] for item in results["items"] if item["status"] not in STATUSES]
    if wrong:
        raise IngestError(f"unknown status for {wrong[0]}")
    keep = ("build", "catalog", "started", "finished", "minutes", "items", "claims")
    return {key: results[key] for key in keep if key in results}


def in_repository(commit):
    return subprocess.run(["git", "cat-file", "-e", f"{commit}^{{commit}}"], cwd=inventory.ROOT,
                          capture_output=True).returncode == 0


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("session", type=Path)
    options = parser.parse_args(arguments)
    results = json.loads((options.session / "results.json").read_text(encoding="utf-8"))
    try:
        kept = check(results, inventory.items(inventory.load()), in_repository)
    except IngestError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    stamp = re.sub(r"[^0-9T]", "", kept["finished"])[:15]
    target = RESULTS / f"{stamp}-{kept['build']['commit'][:7]}.json"
    RESULTS.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(kept, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    counts = {status: sum(item["status"] == status for item in kept["items"]) for status in sorted(STATUSES)}
    print(f"{target.relative_to(inventory.ROOT)}: {counts}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
