#!/usr/bin/env python3
"""git merge driver for docs/parity/*.json: arrays with one record per line. Two branches that change different
fields of a record merge without a conflict. Use it with:

  git config merge.ledger.driver "$PWD/scripts/parity/merge-ledger.py %O %A %B"
  echo 'docs/parity/*.json merge=ledger' >> "$(git rev-parse --git-path info/attributes)"
"""
import json
import sys


def load(path):
    """The records of a file, or exit 1: git then reports a conflict."""
    try:
        with open(path, encoding="utf-8") as file:
            records = json.load(file)
    except ValueError:
        sys.exit(1)
    if not isinstance(records, list):
        sys.exit(1)
    return records


def key(record):
    return str(record.get("issue") or record.get("review") or record.get("id"))


def field(name, ours, theirs):
    """One field that both sides changed."""
    if name == "tests":
        return [*ours, *(test for test in theirs if test not in ours)]
    if name == "state":
        return "fixed" if "fixed" in (ours, theirs) else ours
    if name == "now":
        return max(ours, theirs, key=["no", "partial", "yes"].index)
    if name in ("now_evidence", "evidence"):
        return f"{ours}, {theirs}" if isinstance(ours, str) and isinstance(theirs, str) else ours
    return theirs


def pick(base, ours, theirs):
    """Three-way merge of one record."""
    if theirs is None or theirs == base:
        return ours
    if ours == base:
        return theirs
    base = base or {}
    merged = {}
    for name in [*ours, *(name for name in theirs if name not in ours)]:
        was, mine, other = base.get(name), ours.get(name), theirs.get(name)
        if mine == was:
            value = other if name in theirs else None
        elif other in (was, mine) or name not in theirs:
            value = mine
        else:
            value = field(name, mine, other)
        if value is not None:
            merged[name] = value
    return merged


def main(argv):
    base, ours, theirs = (load(path) for path in argv[1:4])
    old, other = {key(record): record for record in base}, {key(record): record for record in theirs}
    known = {key(record) for record in ours}
    merged = [pick(old.get(key(record)), record, other.get(key(record))) for record in ours]
    merged += [record for record in theirs if key(record) not in known]
    with open(argv[2], "w", encoding="utf-8") as file:
        file.write("[\n" + ",\n".join(json.dumps(record, ensure_ascii=False) for record in merged) + "\n]\n")


if __name__ == "__main__":
    main(sys.argv)
