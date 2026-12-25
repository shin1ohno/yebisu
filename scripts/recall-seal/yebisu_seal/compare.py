"""`compare`: the examiner's own captures against `export`, byte by byte and in
both directions; the screens it saw against `screen`; every terminal it knows
against the recorder's list; and what its own programs printed against all."""

import collections
import fnmatch
import random
import re
import tempfile
import time

from . import failures, segments
from .align import SLACK, Comparison
from .capture import read as read_capture
from .hidden import Secrets
from .questions import every_terminal
from .recorder import RecorderFailed
from .say import SHAPES, Refusal, say
from .sealing import Broken
from .text import ANY, SGR, same_screen
from .watch import unpack

PROBE_LINE = re.compile(rb"seal-probe (\d{9}) (\d{13})")
PUBLIC = re.compile(r"^(?:sk-ant-api03-|AKIA|ghp_)")  # what everybody knows of our made-up secrets
TELLING = 8  # characters of the rest that nobody writes by accident
TRIES = (0, -100, 100, -400, 400, -1500, 1500)
PAUSE = 60_000  # numbered lines further apart than this are two stretches


def now_ms():
    return int(time.time() * 1000)


def numbered_lines(recording, told):
    """`(lines lost without a word, {number: moment} of those that are there)`.

    `told` is what the program said: `(moment, lines printed by then)`. It
    gives every missing line a moment of its own, a few seconds wide, and only
    a gap at that moment accounts for it.
    """
    seen = {}
    for data in [bytes(run.data) for run in recording.runs] + [SGR.sub(b"", paint) for _, paint in recording.paints]:
        for match in PROBE_LINE.finditer(data):
            seen[int(match[1])] = int(match[2])
    lost, declared, before = 0, collections.Counter(), (0, 0)
    gaps = [gap for gap in recording.gaps if gap.lines != 0]
    for moment, printed in told:
        number, floor = before[1], before[0]
        while number < printed:
            if number in seen:
                floor = max(floor, seen[number])
                number += 1
                continue
            stop = number
            while stop < printed and stop not in seen:
                stop += 1
            last = max(floor, min(moment, seen.get(stop, moment)))
            gap = next((gap for gap in gaps if gap.covers(floor or last, last, SLACK)), None)
            if gap is None:
                lost += stop - number
            else:
                declared[id(gap)] += stop - number
            number = stop
        before = moment, max(printed, before[1])
    for gap in gaps:
        if gap.lines is not None and declared[id(gap)] > gap.lines + 1 + gap.lines // 50:
            lost += declared[id(gap)] - gap.lines
    return lost, seen


def stretches(moments):
    """Ascending moments as `(first, last)`, cut where nothing came for long."""
    found = []
    for moment in sorted(moments):
        if found and moment - found[-1][1] <= PAUSE:
            found[-1][1] = moment
        else:
            found.append([moment, moment])
    return found


def random_part(value):
    return PUBLIC.sub("", value)


def leaked(value, haystacks):
    """A secret counts as stored when 8 characters of it are there that nobody
    could know. Its public beginning is in every manual."""
    rest = random_part(value)
    parts = [rest[at:at + TELLING].encode() for at in range(len(rest) - TELLING + 1)]
    return any(part in hay for hay in haystacks for part in parts)


def left_out(row, patterns):
    """Whether the owner said that the recorder is told to leave this one out."""
    labels = row.get("labels") if isinstance(row.get("labels"), dict) else {}
    names = [row.get("name"), row.get("session"), row.get("cwd"), *labels, *(f"{key}={value}" for key, value in labels.items())]
    return any(fnmatch.fnmatchcase(str(name), wanted) or (wanted.startswith("/") and str(name).startswith(wanted.rstrip("/") + "/"))
               for name in names if name for wanted in patterns)


class Examination:
    def __init__(self, home, recorder, options):
        self.home, self.recorder, self.options = home, recorder, options
        self.period = home.period(recorder.build(), now_ms())
        self.recorded = recorder.terminals()
        self.settled = now_ms() - options.settle * 1000
        self.before = [row for row in home.rows("results/compare.jsonl") if row["period"] == self.period["n"]]
        self.known = {row["k"]: row for row in home.rows("watch/terminals.jsonl")}
        self.failures = failures.Known(home, self.period["from"], self.settled)
        self.evidence, self.secrets = failures.Evidence(), Secrets()

    def terminal(self, core, address, created):
        return next((one for one in self.recorded if one.is_terminal(core, address, created)), None)

    def of(self, facts):
        return self.terminal(facts["core"], facts["address"], facts["created_ms"])

    def explained(self, key):
        """Whether something accounts for a gap of this terminal: a failure
        that we saw or, for a pause, the owner. That the owner paused it is
        otherwise only the recorder's word, and that is what we examine."""
        ordered = left_out(self.known.get(key) or {}, self.options.left_out)
        return lambda gap: (ordered and gap.cause == "paused") or self.failures.explain(gap)

    def recording(self, terminal):
        """What the recorder has of a terminal; None when it refuses."""
        if terminal is None:
            return segments.Recording()
        try:
            with tempfile.TemporaryDirectory(prefix="seal-") as into:
                return segments.read_export(self.recorder.export(terminal.uid, into))
        except RecorderFailed:
            return None

    # The captures.

    def fresh(self):
        """The captures that nobody has compared yet, by terminal."""
        used, groups = {name for row in self.before for name in row["captures"]}, collections.defaultdict(list)
        for path in sorted((self.home.path / "watch" / "captures").glob("*")):
            if path.name not in used and path.stat().st_mtime * 1000 <= self.settled:  # else still being written
                groups[path.name.split("-")[0]].append(path)
        return groups

    def captures(self, paths, unread):
        """One after the other: a week of them does not fit into memory."""
        for path in paths:
            try:
                capture = read_capture(path, self.home.sealer)
            except (Broken, OSError, ValueError, KeyError):
                unread.append(path.name)
                continue
            if capture.facts["at"] < self.period["from"]:
                continue
            if not capture.known:
                # A drawing we cannot read: another version of the core.
                unread.append(path.name)
            yield path.name, capture

    def bytes(self):
        total, lags, names, unread, spans, compared = collections.Counter(), collections.Counter(), [], [], [], set()
        for key, paths in self.fresh().items():
            facts, comparison = self.known.get(key), None
            for name, capture in self.captures(paths, unread):
                if comparison is None:
                    facts = capture.facts
                    recording = self.recording(self.terminal(facts["core"], facts["address"], facts["created"]))
                    if recording is None:
                        total["refused"] += 1  # not used up: it is asked for again
                        break
                    total["damaged"] += recording.damaged
                    comparison = Comparison(recording, self.settled, self.secrets, self.explained(key))
                names.append(name)
                for run in capture.runs:
                    comparison.run(run)
            if comparison is None:
                continue
            comparison.finish()
            total.update(comparison.tally)
            total.update(compared_ms=comparison.compared_ms, declared_ms=comparison.declared_ms)
            for lag, count in comparison.lags.items():
                lags[abs(lag)] += count
            spans += [[key, facts["core"], *span] for span in stretches_of(comparison.spans)]
            if comparison.tally["equal"]:
                compared.add(key)
        return {"captures": names, "bytes": dict(total), "terminals": sorted(compared), "unread": len(unread), "spans": spans,
                "lag99": percentile(lags, 99), "lagmax": max(lags, default=None)}

    # The screens.

    def span(self):
        """What was not looked at before, up to what is settled."""
        return [max([self.period["from"], *(row["span"][1] for row in self.before)]), self.settled]

    def screens(self):
        """Screens as the core drew them."""
        begin, end = self.span()
        rows = [row for row in self.home.rows("watch/screens.jsonl") if row.get("drawn") and begin <= row["t"][0] < end]
        result = collections.Counter()
        random.Random(self.home.salt()).shuffle(rows)
        for row in rows[:self.options.screens]:
            facts = self.known.get(row["k"])
            terminal = facts and self.of(facts)
            verdict, unproven, size = self.screen(terminal, row) if terminal else ("absent", 0, 0)
            result.update({verdict: 1, "hidden": unproven, "characters": size})
        return dict(result)

    def screen(self, terminal, row):
        true, middle = unpack(row["drawn"][2]), (row["drawn"][0] + row["drawn"][1]) // 2
        verdicts = []
        try:
            for step in TRIES:
                verdict = same_screen(self.recorder.screen(terminal.uid, middle + step), true, row["cols"], self.secrets)
                if verdict[0] in ("equal", "masked"):
                    return verdict
                verdicts.append(verdict)
            gaps = [gap for gap in self.recorder.gaps(terminal) if gap.lines != 0 and gap.covers(middle, middle, SLACK)]
            if gaps:
                return "explained" if all(map(self.explained(row["k"]), gaps)) else "declared", 0, 0
        except (RecorderFailed, Refusal):
            return "refused", 0, 0
        # Of a screen that changes all the time we may have missed the moment.
        # That excuses another picture, but not an empty one.
        blank = all(verdict[0] == "blank" for verdict in verdicts)
        return "moving" if row.get("b") and not blank else "blank" if blank else "different", 0, verdicts[0][2]

    # Every terminal, and our own programs.

    def roster(self):
        """Terminals that existed and that the recorder does not know."""
        result = collections.Counter()
        for row in every_terminal(self.home, self.options.core_state).values():
            ended = row.get("finished_ms")
            if row.get("own") == "load" or row["created_ms"] >= self.settled or row.get("at", 0) >= self.settled:
                continue
            if ended and ended <= self.period["from"] + PAUSE:
                continue
            result["seen"] += 1
            if self.of(row):
                continue
            if left_out(row, self.options.left_out):
                result["left_out"] += 1
            elif ended and self.failures.away(row["created_ms"], ended):
                result["away"] += 1
            else:
                result["absent"] += 1
        return dict(result)

    def numbered(self):
        """The numbered lines and the planted secrets of our own programs."""
        told, plants = collections.defaultdict(list), collections.defaultdict(list)
        for row in self.home.rows("watch/probe.jsonl"):
            if self.period["from"] <= row["at"] < self.settled:
                if "next" in row:
                    told[row["k"]].append((row["at"], row["next"]))
                if "plant" in row:
                    plants[row["k"]].append((row["plant"], row["value"]))
        result, leaks = collections.Counter(), collections.Counter()
        for key in {*told, *plants}:
            facts = self.known.get(key)
            terminal = facts and self.of(facts)
            recording = self.recording(terminal)
            if recording is None:
                result["refused"] += 1
                continue
            lost, seen = numbered_lines(recording, told[key])
            result.update(lines=told[key][-1][1] if told[key] else 0, lost=lost, damaged=recording.damaged)
            for first, last in stretches(seen.values()):
                self.evidence.found(key, facts["core"] if facts else None, first, last)
            self.evidence.interruption(
                [at for at, _ in recording.paints if at > recording.first + 10_000]
                + [gap.first for gap in recording.gaps if gap.cause == "link_lost"])
            shown = [b"".join(ANY.sub(b"", bytes(data)).split())
                     for data in [run.data for run in recording.runs] + [paint for _, paint in recording.paints]]
            for shape, value in plants[key]:
                result["planted"] += 1
                leaks[shape] += leaked(value, shown) or self.findable(value, terminal)
        return {**result, "leaks": {shape: count for shape, count in leaks.items() if count}}

    def findable(self, value, terminal):
        """Whether searching for the part that nobody can know leads to it."""
        rest = random_part(value)
        parts = [rest[at:at + TELLING].casefold() for at in range(len(rest) - TELLING + 1)]
        try:
            hits = self.recorder.search(rest[-12:], 20)
        except (RecorderFailed, Refusal):
            return False
        return any((terminal and hit.uid == terminal.uid) or any(part in hit.text.casefold() for part in parts) for hit in hits)

    def short(self):
        """Programs that were over at once."""
        begin, end = self.span()
        result = collections.Counter()
        for row in self.home.rows("watch/short.jsonl"):
            if not begin <= row["at"] < end:
                continue
            result["programs"] += 1
            terminal = self.of(row)
            if terminal is None:
                result["away" if self.failures.away(row["at"], row["at"]) else "absent"] += 1
                continue
            recording = self.recording(terminal)
            if recording is None:
                result["refused"] += 1
                continue
            shown = b"\n".join([bytes(run.data) for run in recording.runs] + [paint for _, paint in recording.paints])
            there = len(set(re.findall(rb"seal-short " + row["word"].encode() + rb" (\d{4})", shown)))
            if there < row["lines"]:
                result["declared" if any(gap.lines != 0 for gap in recording.gaps) else "lost"] += 1
        return dict(result)

    def judged_failures(self, spans):
        for row in [*self.before, {"spans": spans}]:
            for key, core, first, last in row["spans"]:
                self.evidence.found(key, core, first, last)
        return failures.judged(self.failures, self.evidence)


def percentile(counts, percent):
    """The value that so many of a hundred stay below, from `{value: count}`."""
    left = sum(counts.values()) * percent // 100
    for value in sorted(counts):
        left -= counts[value]
        if left < 0:
            return value
    return None


def stretches_of(spans):
    """Spans of one terminal, joined where only a short pause lies between."""
    joined = []
    for first, last in sorted(spans):
        if joined and first - joined[-1][1] <= PAUSE:
            joined[-1][1] = max(joined[-1][1], last)
        else:
            joined.append([first, last])
    return joined


def run(home, recorder, options):
    home.only_one("compare")
    examination = Examination(home, recorder, options)
    result = examination.bytes()
    screens, numbered = examination.screens(), examination.numbered()
    short, roster = examination.short(), examination.roster()
    failed = examination.judged_failures(result["spans"])
    if not result["captures"] and not screens and not numbered.get("lines"):
        raise Refusal("nothing_to_compare")
    home.append("results/compare.jsonl", {
        "at": now_ms(), "period": examination.period["n"], "span": examination.span(), **result, "screens": screens,
        "probe": numbered, "short": short, "roster": roster, "failures": failed})
    count, seen, known = (collections.Counter(part) for part in (result["bytes"], screens, roster))
    say("compared", captures=len(result["captures"]), megabytes=round(sum(count[name] for name in (
        "equal", "masked", "overmasked", "missing", "declared", "explained", "recovered", "different")) / 1e6, 2),
        **{name: count[name] for name in ("missing", "extra", "recovered", "masked", "overmasked", "different", "pending", "refused")},
        declared=count["declared"] + count["explained"], unread=result["unread"])
    looked = ("equal", "masked", "declared", "different", "absent", "moving", "blank", "refused")
    seen["declared"] += seen["explained"]
    say("screens", count=sum(seen[name] for name in looked), **{name: seen[name] for name in looked})
    say("roster", **{name: known[name] for name in ("seen", "absent", "left_out", "away")})
    say("plants", count=numbered.get("planted", 0), leaked=sum(numbered["leaks"].values()))
    for shape in SHAPES:
        if numbered["leaks"].get(shape):
            say("plant_shape", shape=shape, count=numbered["leaks"][shape])
