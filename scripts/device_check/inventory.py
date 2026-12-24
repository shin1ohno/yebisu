#!/usr/bin/env python3
"""The written device checks as single observations (docs/device-session.md).

device-check/inventory/<part>.json holds the steps of one stretch of a document
and their items. An item quotes the document verbatim, so this check fails when
a document changes a sentence that an item stands for, or gains a line that no
step and no skipped range covers.

    python3 scripts/device_check/inventory.py          # check every part
    python3 scripts/device_check/inventory.py --count
"""
import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INVENTORY = ROOT / "device-check" / "inventory"
KINDS = {"setup", "observe", "record"}
FIELDS = ("quote", "action", "expected", "ja", "kind", "conditions", "topics", "platforms")


class InventoryError(Exception):
    pass


def flat(text):
    """Table bars and line breaks do not count as wording."""
    return re.sub(r"\s+", " ", text.replace("|", " ")).strip()


def load(folder=INVENTORY):
    """Every part, in file name order."""
    parts = []
    for path in sorted(folder.glob("*.json")):
        try:
            parts.append(json.loads(path.read_text(encoding="utf-8")))
        except json.JSONDecodeError as error:
            raise InventoryError(f"{path.name}: {error}") from None
    if not parts:
        raise InventoryError(f"no inventory in {folder}")
    return parts


def items(parts):
    """Items by id; an id used twice is an error."""
    found = {}
    for part in parts:
        for item in part["items"]:
            if item["id"] in found:
                raise InventoryError(f"item {item['id']} appears twice")
            found[item["id"]] = item
    return found


def problems(part, root=ROOT):
    """What is wrong with one part, against the document as it is now."""
    lines = (root / part["file"]).read_text(encoding="utf-8").splitlines()
    first, last = part["start"], part["end"]
    found, covered, steps, counts = [], set(), {}, {}
    for step in part["steps"]:
        start, end = step["line_start"], step["line_end"]
        if step["step_id"] in steps:
            found.append(f"step {step['step_id']} appears twice")
        if not first <= start <= end <= last:
            found.append(f"step {step['step_id']} leaves lines {first}-{last}")
        steps[step["step_id"]] = flat("\n".join(lines[start - 1:end]))
        covered.update(range(start, end + 1))
    for gap in part["skipped"]:
        if not gap.get("reason"):
            found.append(f"lines {gap['line_start']}-{gap['line_end']} are skipped without a reason")
        covered.update(range(gap["line_start"], gap["line_end"] + 1))
    for item in part["items"]:
        name, step = item["id"], item["step_id"]
        if step not in steps:
            found.append(f"{name}: unknown step {step}")
            continue
        counts[step] = counts.get(step, 0) + 1
        found += [f"{name}: {field} is empty" for field in FIELDS if item.get(field) in (None, "")]
        if item.get("kind") not in KINDS:
            found.append(f"{name}: unknown kind {item.get('kind')}")
        quotes = item["quote"] if isinstance(item["quote"], list) else [item["quote"]]
        found += [f"{name}: the document no longer says {quote[:80]!r}"
                  for quote in quotes if flat(quote) not in steps[step]]
    found += [f"step {step} has no item" for step in steps if step not in counts]
    for number in range(first, last + 1):
        text = lines[number - 1] if number <= len(lines) else ""
        if text.strip() and not text.startswith("#") and number not in covered:
            found.append(f"{part['file']}:{number} belongs to no step: {text[:80]!r}")
    return found


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--count", action="store_true", help="print the counts only")
    options = parser.parse_args(arguments)
    parts = load()
    total = len(items(parts))
    steps = sum(len(part["steps"]) for part in parts)
    if options.count:
        print(f"{steps} steps, {total} observations")
        return 0
    found = [f"{part['chunk']}: {problem}" for part in parts for problem in problems(part)]
    for problem in found:
        print(problem, file=sys.stderr)
    print(f"{steps} steps, {total} observations, {len(found)} problems")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
