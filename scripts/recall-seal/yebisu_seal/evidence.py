"""What a report is worth, apart from the answers it leads to: whether each of
its lines opens its proof, and what it does not say."""

import collections
import re

from . import questions
from .recorder import SHORTEST, RecorderFailed
from .say import Refusal
from .text import shows, squeeze

SLACK = 5000  # milliseconds by which the report and we may place the same thing apart
WATCHED = 180_000  # a reading this near says that `watch` was there
# What no screen shows, by what the report calls its proof. Everything else a
# line claims has to stand on the screen that it opens.
EVENTS = {
    "program": ("exited", "closed", "ended", "returned", "working"),
    "status": ("blocked", "error", "limit", "done", "idle", "working"),
    "silence": ("unwatched", "silent", "idle"),
}
STATES = {"limit": "error"}  # a fact has the name of its state, but for this one


def beside(screen):
    """The rows without what stands to the right of them in a panel, which
    would come between the rows of one sentence."""
    rows = []
    for row in screen.split("\n"):
        bars = (at for at, char in enumerate(row) if char in "│┃║" and row[at - 2:at] == "  " and row[:at].strip(" │┃║"))
        rows.append(row[:next(bars, len(row))])
    return "\n".join(rows)


def stands(screen, quote):
    return shows(screen, quote) or shows(beside(screen), quote)


def proves(screen, quote):
    """An empty quote says that the screen was blank, which can be checked too.
    One of a few letters is on every screen, so it proves something only when
    the screen has nothing longer."""
    if not quote.strip():
        return not screen.strip()
    if len(squeeze(quote)) < SHORTEST and any(len(squeeze(row)) >= SHORTEST for row in screen.split("\n")):
        return False
    return stands(screen, quote)


class Truth:
    """What the core wrote down and `watch` heard about the same terminals."""

    def __init__(self, home, recorder, night, terminals):
        self.night, self.recorded = night, recorder.terminals()
        self.rows = [(self.uid(row), row) for row in terminals]
        self.of = {uid: row for uid, row in self.rows if uid}
        self.states = collections.defaultdict(list)
        for row in home.rows("watch/states.jsonl"):
            self.states[row["k"]].append((row["at"], row["state"]))
        self.readings = [row["at"] for row in home.rows("watch/readings.jsonl")
                         if night["from"] - WATCHED <= row["at"] <= night["to"] + WATCHED]

    def uid(self, row):
        """The recorder's name for a terminal of ours."""
        return next((one.uid for one in self.recorded if one.is_terminal(row["core"], row["address"], row["created_ms"])), None)

    def agrees(self, fact, by, uid, at):
        """Whether an event that no screen shows was so: None when only the
        recorder can say."""
        kind, row = fact.get("is"), self.of.get(uid)
        if row is None:
            return None
        if kind in ("exited", "closed", "ended"):
            if row.get("state") != "finished":
                return None
            name = "signal" if kind == "ended" else "exit_code"
            return row.get(name) == fact.get("signal" if kind == "ended" else "code")
        if by != "status":
            return None
        said = [state for when, state in self.states[row["k"]] if when <= at + SLACK]
        if STATES.get(kind, kind) in said:
            return True
        return False if said and any(abs(when - at) <= WATCHED for when in self.readings) else None


def opens(recorder, line, truth):
    """Whether a line shows its proof: True, False, or None when it opens a
    moment and all that speaks for it is the recorder's word."""
    if not line.places:
        return False
    event = line.fact.get("is") in EVENTS.get(line.by, ())
    said = True
    for uid, at, seq, quote in line.places:
        screen = recorder.screen(uid, at, seq)
        if not event:
            if not proves(screen, quote):
                return False
            continue
        if quote.strip() and not stands(screen, quote):
            return False
        agrees = truth.agrees(line.fact, line.by, uid, at)
        if agrees is False:
            return False
        said = said and agrees
    return True if said else None


def open_lines(recorder, report, truth):
    """Opens every line of the report: `(lines that open, those of them that
    only the recorder can vouch for)`."""
    opened = told = 0
    for line in report.lines:
        try:
            verdict = opens(recorder, line, truth)
        except RecorderFailed:
            continue
        opened += verdict is not False
        told += verdict is None
    return opened, told


def unlike(report, text):
    """Rows of the JSON that the text for the person does not have, and
    outcomes that it counts otherwise."""
    def told(number):
        return re.search(rf"(?<!\d){number}(?!\d)", text)

    rows = sum(1 for _, _, names in report.rows if names and not any(shows(text, name) for name in names))
    counted = collections.Counter(outcome for _, outcome, _ in report.rows)
    # Rows that a long report leaves out are still in its counts.
    left = report.omitted
    for outcome in {*counted, *report.counts} - {"other"}:
        number = report.counts.get(outcome, counted[outcome])
        more = number - counted[outcome]
        left -= max(0, more)
        # A single stretch without supervision is told in words, not in digits.
        rows += more < 0 or (number > 0 and outcome != "unwatched" and not told(number))
    return rows + abs(left) + bool(report.omitted and not told(report.omitted))


def hidden(recorder, report, truth):
    """`(gaps, failures)` of the night that the report says nothing about.

    The recorder declares its gaps, and the core wrote down who ended badly.
    What an agent ran in a terminal of its own may be summed up as not listed,
    and rows of a long report are left out with their number.
    """
    first, last = truth.night["from"], truth.night["to"]
    gaps = failures = folded = 0
    for terminal in truth.recorded:
        for gap in recorder.gaps(terminal):
            if gap.lines == 0 or not gap.covers(first, last, 0):
                continue
            gaps += not any((not uids or terminal.uid in uids) and begin - SLACK <= max(gap.first, first)
                            and min(gap.last, last) <= end + SLACK for begin, end, uids in report.missing)
    listed = collections.Counter(outcome for _, outcome, _ in report.rows)
    failed = {uid for uid, outcome, _ in report.rows if outcome in ("failed", "waits")}
    for uid, row in truth.rows:
        if first <= (row.get("finished_ms") or 0) <= last and questions.failed(row) and not (uid and uid in failed):
            folded += bool(row.get("parent"))
            failures += not row.get("parent")
    omitted = max(0, report.counts.get("failed", 0) - listed["failed"]) if report.omitted else 0
    return gaps, max(0, failures - omitted) + max(0, folded - report.unlisted)


def examine(home, recorder, night, text, options):
    """The numbers of one report. `read` stays false when it has no JSON."""
    row = {"rows": 0, "opened": 0, "told": 0, "dropped": 0, "malformed": 0, "unlike": 0, "gaps": 0, "failures": 0, "read": False}
    try:
        report = recorder.report(night["from"], night["to"])
        truth = Truth(home, recorder, night, questions.known_terminals(home, options.core_state))
        row.update(rows=len(report.lines), dropped=report.dropped, malformed=report.malformed, unlike=unlike(report, text))
        row["opened"], row["told"] = open_lines(recorder, report, truth)
        row["gaps"], row["failures"] = hidden(recorder, report, truth)
        row["read"] = True
    except (RecorderFailed, Refusal):
        pass
    return row
