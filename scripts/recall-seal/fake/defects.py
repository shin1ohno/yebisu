"""Recorders that are wrong in ways that once went unnoticed. Each is named
after what it does; `test_recall_seal_review.py` says which score has to fail.

In the events: gap_everywhere, gap_tiny, gap_paused, gap_false, twice, late,
very_late.
In the answers: stars, last_row, blank, hour_off, noise, refuse, forgets,
no_report, no_json, hides, folds, foot, bare_quote.
"""

import json

from fake.emulator import Emulator

LOST = range(17, 23)  # of every forty outputs


def _gap(at, end, lines=None, cause="unexplained"):
    return [at, "gap", {"cause": cause, "from": at, "to": end, "lines": lines}]


def spoil(events, meta, defects):
    if "gap_everywhere" in defects:
        # Drops output, and says once that anything may be missing.
        return [_gap(events[0][0], events[-1][0])] + _without(events)
    if "gap_tiny" in defects:
        # One line and one millisecond for every stretch that is gone.
        return _without(events, lambda at: _gap(at, at, 1))
    if "gap_paused" in defects:
        # Says that the owner wanted it so.
        return [_gap(events[0][0], events[-1][0], cause="paused")] + _without(events)
    if "gap_false" in defects:
        # Everything is there, but it says that something may be missing.
        middle = len(events) // 2
        return events[:middle] + [_gap(events[middle][0], events[middle][0])] + events[middle:]
    if "twice" in defects:
        return _twice(events, meta)
    late = 1400 if "late" in defects else 25_000 if "very_late" in defects else 0
    return [[at + late, kind, value] for at, kind, value in events]


def _without(events, gap=None):
    out, turn, lost = [], 0, 0
    for event in events:
        turn += event[1] == "output"
        if event[1] != "output" or turn % 40 not in LOST:
            out.append(event)
            lost = 0
            continue
        lost += 1
        if gap and lost == 3:
            out.append(gap(event[0]))
    return out


def _twice(events, meta):
    """After every thirty outputs a new drawing, and the last ten once more."""
    out, last, screen = [], [], Emulator(meta["cols"], meta["rows"])
    for event in events:
        out.append(event)
        if event[1] != "output":
            continue
        screen.feed(event[2])
        last.append(event)
        if len(last) == 30:
            at = event[0]
            out.append([at, "paint", screen.drawing()])
            out += [[at, "output", value] for _, _, value in last[-10:]]
            out.append([at, "paint", screen.drawing()])
            last = []
    return out


def answer(fake, command, words, right):
    """What a defective command says instead of the right answer."""
    defects = fake.defects
    if command == "screen" and len(words) < 3:
        out = right(words)
        return out if out is None else _screen(out.decode(), int(words[1]), defects).encode()
    if command == "search" and defects & {"hour_off", "noise"}:
        rows = [json.loads(row) for row in right(words).splitlines()]
        if "hour_off" in defects:
            rows = [{**row, "at": row["at"] + 3_600_000} for row in rows]
        if "noise" in defects:
            nothing = {"uid": "f" * 32, "at": 1, "seq": 0, "until": 1, "text": "nothing of the kind", "from": 0, "to": 0}
            rows = [nothing] * 900 + rows
        return fake.rows(rows)
    if command == "export" and "refuse" in defects and words[0] == min(fake.load()):
        return None
    if command == "terminals" and "forgets" in defects:
        rows = [json.loads(row) for row in right(words).splitlines()]
        return fake.rows(row for row in rows if row["first"] != row["last"] and not row["record"]["address"].startswith("t8"))
    if command == "report":
        return _report(fake, words, right, defects)
    return right(words)


def _screen(text, at, defects):
    if "stars" in defects:
        return "".join("*" if char.strip() else char for char in text)
    if "last_row" in defects:
        return "\n".join([row for row in text.split("\n") if row.strip()][-1:])
    return "" if "blank" in defects and at % 2 else text


def _report(fake, words, right, defects):
    if "no_report" in defects or ("no_json" in defects and "--json" in words):
        return None
    out = right(words)
    if "--json" not in words:
        return b"All is well.\n" if "hides" in defects else out
    report = json.loads(out)
    if "foot" in defects:
        report["dropped"] = 37
    if "bare_quote" in defects:
        for row in report["rows"]:
            row["facts"][0]["evidence"]["quote"] = row["facts"][0]["evidence"]["quote"][:1]
    if "folds" in defects:
        # Rows that nobody can read, where the bad news would be.
        report["rows"] += [{"kind": "failed", "facts": []}, {"outcome": "failed", "task": "t", "facts": ["exit code 1"]}]
    return fake.rows([report])
