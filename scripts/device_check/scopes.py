#!/usr/bin/env python3
"""Which items each "the results are recorded" item is about.

    python3 scripts/device_check/scopes.py          # is scopes.json up to date?
    python3 scripts/device_check/scopes.py --write

Some written steps ask only that the results of a section are recorded. The app
settles them alone by reading its results back (`results_complete` and
`results_decided`, crates/yebisu-check/src/review/results.rs), and it knows
neither the inventory nor the proof plans. So this writes the list for each of
them into crates/yebisu-check/scopes.json, by platform: an item that points at
another stands for it, and what a machine proves, the Mac settles or nothing is
left to observe of is joined by status.py instead.
"""
import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import inventory  # noqa: E402
import mac_checks  # noqa: E402
import status  # noqa: E402

SCOPES = inventory.ROOT / "crates" / "yebisu-check" / "scopes.json"
# The record item, what it is about (a prefix that ends a group, or an item), and
# what more it wants (crates/yebisu-check/src/review/scope.rs).
ABOUT = {
    "dc-152-p15/12.8": (["dc-152-p15/12.5", "dc-152-p15/12.6", "dc-152-p15/12.7"], "unproduced"),
    "dc-157/pre.1": (["dc-157/"], "in_order"),
    "dc-cjk-sel/150-6.5": (["dc-cjk-sel/150-3.", *(f"dc-cjk-sel/150-4.{n}" for n in range(1, 5)),
                            "dc-cjk-sel/150-6.1"], None),
    "dc-cjk-sel/150-6.6": ([*(f"dc-cjk-sel/150-4.{n}" for n in range(5, 9)), "dc-cjk-sel/150-5.1",
                            "dc-cjk-sel/150-5.2", "dc-cjk-sel/150-6.1"], None),
    "dc-cjk-sel/151-6.5": (["dc-cjk-sel/151-"], None),
    "dc-linkhold/record.6": ([f"dc-linkhold/D{n}." for n in range(1, 7)], None),
    "dc-log-p8/log-5.1": ([f"dc-log-p8/log-{n}." for n in range(1, 5)], None),
    "dc-menu-inactive/155-7.12": (["dc-menu-inactive/155-"], None),
    "dc-p0p1/p1.16": (None, None),
    "dc-p11-154/154-8.2": (["dc-p11-154/154-"], "reasons"),
    "dc-p11-154/P11-2.17": (["dc-p11-154/P11-"], None),
    "dc-p2/6.8": (["dc-p2/"], None),
    "dc-p3/8.3": ([f"dc-p3/5.{n}" for n in range(1, 9)], None),
    "dc-p3/8.4": ([*(f"dc-p3/5.{n}" for n in range(1, 9)), "dc-p3/5.10"], None),
    "dc-p3/8.5": (["dc-p3/7.1", "dc-p3/7.2"], None),
    "dc-p3/8.7": (["dc-p0p1/p0-box6.3", "dc-p2/8.1"], None),
    "dc-p4/12.1": (["dc-p4/"], None),
    "dc-p5p6/p5-record.1": (["dc-p5p6/p5-"], None),
    "dc-p7/8.9": (["dc-p7/"], None),
    "dc-p9p10/p9-record.1": (["dc-p9p10/p9-", "dc-p9p10/p9r-"], None),
    "dc-panes-enter/enter-prep.7": (["dc-panes-enter/enter-"], None),
    "dc-panes-enter/panes-prep.4": (["dc-panes-enter/panes-"], None),
    "dc-r1r2/r1-5.2": (["dc-r1r2/r1-3.", "dc-r1r2/r1-4."], None),
    "dc-r1r2/r2-5.3": (["dc-r1r2/r2-2.", "dc-r1r2/r2-3.", "dc-r1r2/r2-4.",
                        *(f"dc-p4/{n}." for n in range(2, 12))], None),
    "dc-r3r4/r3-4.9": (["dc-r3r4/r3-"], None),
    "dc-r3r4/r4-5.4": (["dc-r3r4/r4-"], None),
    "dc-r5r6/r5-5.7": (["dc-r5r6/r5-"], None),
    "dc-r5r6/r6-5.1": (["dc-r5r6/r6-"], None),
    "dc-r5r6/r6-followup.8": ([f"dc-r5r6/r6-followup.{n}" for n in range(1, 8)], None),
    "dc-ssh/record.4": ([*(f"dc-ssh/D{n}." for n in range(0, 12)), "dc-ssh/Perf."], None),
    "dc-ssh/record.5": ([*(f"dc-ssh/D{n}." for n in range(0, 12)), "dc-ssh/Perf."], None),
    "grace/record.5": ([f"grace/{n}." for n in range(1, 8)], None),
    "p15h/seq-2.10": (["p15h/seq-1.", "p15h/seq-2."], None),
}


# Items whose record asks for no gesture of its own: each has passed when all of these
# have, by a machine or on the device, and failed with the first of them.
JOINED = {
    "dc-r1r2/r2-5.1": [f"dc-p4/{n}." for n in range(2, 12)],
    "dc-r3r4/r3-4.7": [*(f"dc-p5p6/p5-3.{n}" for n in range(1, 7)), "dc-p5p6/p5-4.2", "dc-p5p6/p5-4.3", "dc-p5p6/p5-5."],
    "dc-r3r4/r4-5.1": ["dc-p5p6/p6-6."],
    "dc-r3r4/r4-5.3": ["dc-p5p6/p6-5."],
    "dc-r5r6/r5-5.3": ["dc-r1r2/r2-5.1", "dc-p5p6/p5-3.4", "dc-p5p6/p5-8.2"],
    "dc-r5r6/r5-5.4": ["dc-r1r2/r2-5.1", *(f"dc-p5p6/p5-3.{n}" for n in range(1, 8)), "dc-p5p6/p5-8.2", "dc-p5p6/p5-8.3",
                       "dc-p5p6/p6-5.6", "dc-p5p6/p6-5.7"],
    "dc-r5r6/r5-5.5": ["dc-p5p6/p5-8.2", "dc-p5p6/p5-8.3", "dc-p5p6/p6-5.5", "dc-p5p6/p6-5.6", "dc-p5p6/p6-5.7"],
    "dc-r5r6/r5-5.6": [*(f"dc-p4/10.{n}" for n in (2, 4, 5, 7)), *(f"dc-p5p6/p5-3.{n}" for n in (3, 4, 5, 7)),
                       "dc-p5p6/p5-5.3", "dc-p5p6/p6-7.5"],
}


def names(about, item):
    return any(status.named(one, item) for one in about)


def scope(record, known, proofs, mac):
    about, rule = ABOUT[record]
    found = {"rule": rule} if rule else {}
    if about is None:
        return {**found, "whole_session": True}
    for platform in ("ipad", "mac"):
        listed = []
        for name, item in known.items():
            if name == record or not names(about, name) or platform not in item["platforms"]:
                continue
            target = status.follow(name, proofs)
            waits = proofs.get(target, {}).get("route") in status.HANDS and target not in mac
            if waits and target != record and target not in listed:
                listed.append(target)
        if listed:
            found[platform] = listed
    return found


def scopes(known=None, proofs=None, mac=None):
    known = known or inventory.items(inventory.load())
    proofs = proofs or status.records()
    mac = {*mac_checks.ITEMS, *mac_checks.OWNERS_MAC} if mac is None else mac
    return {record: scope(record, known, proofs, mac) for record in sorted(ABOUT)}


def text():
    lines = [f"{json.dumps(name)}: {json.dumps(one)}" for name, one in scopes().items()]
    return "{\n" + ",\n".join(lines) + "\n}\n"


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--write", action="store_true")
    options = parser.parse_args(arguments)
    if options.write:
        SCOPES.write_text(text(), encoding="utf-8")
    if not SCOPES.exists() or SCOPES.read_text(encoding="utf-8") != text():
        print("error: scopes.json is out of date; run scripts/device_check/scopes.py --write", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
