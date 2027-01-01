"""Take the guided device session's files from a copy of the app's container.

Standard library only; run with `python3 -I -B`.

    collect COPY TARGET
        Put every session of COPY into TARGET, one directory each, and print
        one line per session. COPY is what `devicectl device copy from` made
        of Documents/device-check: the sessions, or one directory named
        device-check that holds them. A session already in TARGET is replaced
        as a whole; others stay. The owner's settings, which a session keeps
        beside its files while it runs, are left out. Exit 1 when COPY holds
        no session.

docs/device-session.md describes the files.
"""

import json
from pathlib import Path
import shutil
import sys

RESULTS = "results.json"
EVENTS = "events.jsonl"
OWNER = "owner"


def sessions(copy):
    """The session directories in COPY, oldest first: their names are start times."""
    inner = copy / "device-check"
    root = inner if inner.is_dir() else copy
    return sorted(path for path in root.iterdir()
                  if path.is_dir() and (path / EVENTS).is_file())


def describe(session):
    """One line about a session, from its results; says when they cannot be read."""
    try:
        results = json.loads((session / RESULTS).read_text(encoding="utf-8"))
        build, items = results["build"], results["items"]
        counts = {}
        for item in items:
            counts[item["status"]] = counts.get(item["status"], 0) + 1
        state = "finished" if results["finished"] else "unfinished"
        tally = ", ".join(f"{count} {status}" for status, count in sorted(counts.items()))
        return (f"{session.name}: {state}, {build['environment']}, commit {build['commit'][:12]}, "
                f"{tally or 'no result yet'}")
    except (OSError, ValueError, KeyError, TypeError) as error:
        return f"{session.name}: results unreadable ({type(error).__name__})"


def collect(copy, target):
    found = sessions(copy)
    target.mkdir(parents=True, exist_ok=True)
    for session in found:
        pending = target / f".{session.name}.pending"
        shutil.rmtree(pending, ignore_errors=True)
        shutil.copytree(session, pending, ignore=shutil.ignore_patterns(OWNER, "*.pending"))
        shutil.rmtree(target / session.name, ignore_errors=True)
        pending.rename(target / session.name)
    return [target / session.name for session in found]


def main(argv):
    if len(argv) != 3 or argv[0] != "collect":
        print(__doc__, file=sys.stderr)
        return 2
    copy, target = Path(argv[1]), Path(argv[2])
    if not copy.is_dir():
        print("error: devicectl copied no directory", file=sys.stderr)
        return 1
    collected = collect(copy, target)
    if not collected:
        print("error: no device session is on the iPad yet", file=sys.stderr)
        return 1
    for session in collected:
        print(describe(session))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
