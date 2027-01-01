"""`phrases`: searches what stood on real screens, opens every hit, and says
why the missing ones are missing."""

import collections
import random
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor

from . import segments
from .capture import PART_TIME
from .capture import read as read_capture
from .hidden import Secrets
from .home import day_end, day_of
from .recorder import RecorderFailed
from .say import KINDS, LANGUAGES, MISSES, Refusal, say
from .sealing import Broken
from .text import SGR, hidden_at, language, phrases_of, plain_line, shows, squeeze
from .watch import unpack

SLACK = 2000  # milliseconds a declared gap may be off
EARLY = 5000  # milliseconds a first appearance may lie behind the moment we saw it
LONG_PER_CAPTURE = 6
EACH_SCREEN = 2  # phrases of one screen
EACH_TERMINAL = 12  # and of one terminal on one day: they are found or lost together
FIRST = 20  # results a person looks through
OPENED = 3  # results without the words that are opened, in case the screen has them
PRIVATE = "results/phrases-private.jsonl"


def now_ms():
    return int(time.time() * 1000)


class Phrase:
    def __init__(self, key, at, kind, words, around):
        self.key, self.at, self.kind, self.words, self.around = key, at, kind, words, around
        self.language = language(words)
        # Which results came back: how many, how many without the words, and
        # the place of the first right one among all.
        self.hits = self.strange = 0
        self.rank = None


def from_screens(rows, dice):
    """At most two phrases from each screen, and only from lines that stood
    for a second."""
    found, brief = [], 0
    for row in rows:
        first = unpack(row["a"])
        lines = first.split("\n")
        if row.get("b"):
            later = set(unpack(row["b"]).split("\n"))
            stood = [line if line in later else "" for line in lines]
            brief += sum(1 for line, kept in zip(lines, stood) if line.strip() and not kept)
            lines = stood
        some = phrases_of(lines, row["cols"], row["redrawn"], dice)
        for kind, words in dice.sample(some, min(EACH_SCREEN, len(some))):
            found.append(Phrase(row["k"], (row["t"][0] + row["t"][1]) // 2, kind, words, first))
    return found, brief


def from_long_output(capture, dice):
    """Phrases that nobody had the time to read on the screen: lines well
    inside a stretch of output longer than three screens within a second."""
    found, rows = [], capture.facts["rows"]
    for run in capture.runs:
        if len(run.data) > 32 << 20:
            continue
        lines, at = [], 0
        for raw in bytes(run.data).split(b"\n"):
            lines.append((at, raw))
            at += len(raw) + 1
        moments = [run.moment(at) for at, _ in lines]
        middle, places = rows + rows // 2, []
        for index in range(middle, len(lines) - middle):
            if moments[index + middle] - moments[index - middle] <= 1000:
                places.append(index)
        for index in dice.sample(places, min(LONG_PER_CAPTURE, len(places))):
            near = [plain_line(raw) for _, raw in lines[index - 1:index + 2]]
            if None in near:
                continue
            # The kind says where it stood, whether or not the line wrapped.
            for _, words in phrases_of([near[1]], capture.facts["cols"], False, dice):
                found.append(Phrase(capture.facts["k"], moments[index], "long", words, "\n".join(near)))
    return found


def _evenly(phrases, dice):
    """The phrases in an order that takes from every kind in turn."""
    by_kind = {kind: [phrase for phrase in phrases if phrase.kind == kind] for kind in KINDS}
    for kind in KINDS:
        dice.shuffle(by_kind[kind])
    out = []
    while any(by_kind.values()):
        # Not always the same kind first: a terminal gives only a few.
        out += [by_kind[kind].pop() for kind in dice.sample(KINDS, len(KINDS)) if by_kind[kind]]
    return out


def few_of_each(phrases, dice):
    """What one terminal gives on one day, half of it Japanese if it can."""
    groups = collections.defaultdict(list)
    for phrase in phrases:
        groups[phrase.key, day_of(phrase.at)].append(phrase)
    kept = []
    for group in groups.values():
        halves = [_evenly([p for p in group if p.language == wanted], dice) for wanted in LANGUAGES]
        kept += [phrase for half in halves for phrase in half[:EACH_TERMINAL // 2]]
    return kept


def spread(phrases, limit, dice):
    """Half Japanese, half not, and in each half as even over the kinds as the
    material allows. Hard kinds get more weight than they have in a night."""
    halves = [_evenly([p for p in phrases if p.language == wanted], dice) for wanted in LANGUAGES]
    size = min(limit // 2, *map(len, halves))
    return [phrase for half in halves for phrase in half[:size]]


class Judge:
    """Decides about one phrase at a time, through the command line only."""

    def __init__(self, recorder, identities):
        self.recorder, self.secrets = recorder, Secrets()
        self.recorded = recorder.terminals()
        self.identities = identities  # our key -> (core, address, created)
        self.exports, self.lock = {}, threading.Lock()

    def terminal(self, key):
        core, address, created = self.identities[key]
        return next((one for one in self.recorded if one.is_terminal(core, address, created)), None)

    def in_gap(self, terminal, at):
        return any(gap.lines != 0 and gap.covers(at, at, SLACK) for gap in self.recorder.gaps(terminal))

    def judge(self, phrase):
        try:
            return self._judge(phrase)
        except (RecorderFailed, Refusal):
            return "refused"

    def _judge(self, phrase):
        terminal = self.terminal(phrase.key)
        if terminal is None:
            return "not recorded"
        hits = self.hits(terminal, phrase.words, phrase)
        if not hits:
            return self.why(terminal, phrase)
        # The first one is what a person opens. It has to open by its number
        # and by its moment alone, and they have to be the same place.
        shown = self.recorder.screen(hits[0].uid, hits[0].at, hits[0].seq)
        if not shows(shown, phrase.words):
            return self.masked(shown, phrase) or "wrong moment"
        if not any(hit.at <= phrase.at + EARLY for hit in hits) or not self.at_its_moment(terminal, hits[0], phrase):
            return "wrong moment"
        return "found"

    def at_its_moment(self, terminal, hit, phrase):
        if hit.seq is not None and self.moment_of(terminal, hit.seq) != hit.at:
            return False
        if shows(self.recorder.screen(hit.uid, hit.at), phrase.words):
            return True
        # Later output of the same millisecond may have pushed it away.
        return hit.seq is not None and self.moment_of(terminal, hit.seq + 1) == hit.at

    def moment_of(self, terminal, seq):
        """When the event with this number happened, from the segments."""
        with self.lock:
            known = self.exports.get(terminal.uid)
            moment = known and known.moment_of(seq)
            if moment is None:
                # A terminal that still runs has grown since the last look.
                with tempfile.TemporaryDirectory(prefix="seal-") as into:
                    recording = segments.read_export(self.recorder.export(terminal.uid, into))
                self.exports[terminal.uid] = segments.Recording(moments=recording.moments)
                moment = self.exports[terminal.uid].moment_of(seq)
        return moment

    def masked(self, shown, phrase):
        """`"masked"` when the examiner sees a secret there itself."""
        places = hidden_at(shown, phrase.around, phrase.words)
        if places is None:
            return None
        return "overmasked" if self.secrets.hide(phrase.around, places) else "masked"

    def hits(self, terminal, words, phrase=None):
        """Hits in this terminal: the same words elsewhere would hide a loss."""
        for limit in (1000, 100_000):
            hits = self.recorder.search(words, limit)
            here = [hit for hit in hits if hit.uid == terminal.uid]
            if phrase and limit == 1000:
                self.look_through(hits, terminal, phrase)
            # The newest come first: of what is printed all the time the hit that we
            # look for may be behind a thousand others.
            if len(hits) < limit or (here and (phrase is None or any(hit.at <= phrase.at + EARLY for hit in here))):
                break
        return here

    def look_through(self, hits, terminal, phrase):
        """Whether what came back has the words that were asked for."""
        wanted, without = squeeze(phrase.words), []
        phrase.hits = len(hits)
        for rank, hit in enumerate(hits, 1):
            if wanted not in squeeze(hit.text):
                without.append(hit)
            elif hit.uid == terminal.uid and phrase.rank is None:
                phrase.rank = rank
        # Words across two rows: the text of the hit may be only one of them.
        shown = 0
        for hit in without[:OPENED]:
            try:
                shown += shows(self.recorder.screen(hit.uid, hit.at, hit.seq), phrase.words)
            except RecorderFailed:
                break
        if without and shown < min(OPENED, len(without)):
            phrase.strange = len(without) - shown

    def why(self, terminal, phrase):
        shown = self.recorder.screen(terminal.uid, phrase.at)
        if shows(shown, phrase.words):
            return "search" if self.extracted(terminal, phrase) else "extraction"
        if masked := self.masked(shown, phrase):
            return masked
        if self.in_gap(terminal, phrase.at):
            return "declared gap"
        bytes_say = self.in_bytes(terminal, phrase) if phrase.kind == "long" else None
        if bytes_say == "there":
            return "search" if self.extracted(terminal, phrase) else "extraction"
        return bytes_say or "not recorded"

    def extracted(self, terminal, phrase):
        """Whether the recorder's text holds the phrase although searching for
        it fails: parts of it lead to a line that has it whole."""
        solid, words = squeeze(phrase.words), phrase.words
        half, middle = len(words) // 2, len(words) // 2 - 3
        for part in (words[:half], words[half:], words[:6], words[middle:middle + 6], words[-6:]):
            if part.strip() and any(solid in squeeze(hit.text) for hit in self.hits(terminal, part.strip())):
                return True
        return False

    def in_bytes(self, terminal, phrase):
        """`"there"`, what `masked` says, or None for a line that rushed by and
        is on no screen that one can ask for."""
        with tempfile.TemporaryDirectory(prefix="seal-") as into:
            recording = segments.read_export(self.recorder.export(terminal.uid, into))
        before = phrase.around.split("\n")[0].encode()
        for run in recording.runs:
            if phrase.words.encode() in run.data:
                return "there"
            at = run.data.find(before) if before.strip() else -1
            if at >= 0:
                near = SGR.sub(b"", bytes(run.data[at:at + 8 * len(phrase.around.encode()) + 256]))
                if masked := self.masked(near.decode("utf-8", "replace"), phrase):
                    return masked
        return None


def identities(home):
    return {row["k"]: (row["core"], row["address"], row["created_ms"]) for row in home.rows("watch/terminals.jsonl")}


def finished_days(home, now):
    """Days that are over, all under the present build, and never used."""
    periods = home.periods()
    if not periods:
        return []
    begin = periods[-1]["from"]
    used = {day for row in home.rows("results/phrases.jsonl") for day in row["days"]}
    days = {day_of(row["t"][0]) for row in home.rows("watch/screens.jsonl") if row["t"][0] >= begin}
    return sorted(day for day in days if day not in used and day_end(day) <= now)


def draw(home, days, limit, dice):
    begin, chosen = home.periods()[-1]["from"], set(days)

    def counts(at):
        return at >= begin and day_of(at) in chosen

    rows = [row for row in home.rows("watch/screens.jsonl") if counts(row["t"][0])]
    phrases, brief = from_screens(rows, dice)
    for path in sorted((home.path / "watch" / "captures").glob("*")):
        began = int(path.name.split("-")[1])
        if not {day_of(began), day_of(began + PART_TIME)} & chosen:
            continue
        try:
            capture = read_capture(path, home.sealer)
        except (Broken, OSError, ValueError, KeyError):
            continue
        phrases += [phrase for phrase in from_long_output(capture, dice) if counts(phrase.at)]
    unique = list({(phrase.key, squeeze(phrase.words)): phrase for phrase in phrases}.values())
    return spread(few_of_each(unique, dice), limit, dice), brief


def clusters(phrases, outcomes):
    """`[terminal, day, found, missed]`: what is found or lost together."""
    found = collections.defaultdict(lambda: [0, 0])
    for phrase, outcome in zip(phrases, outcomes):
        if outcome != "masked":
            found[phrase.key, day_of(phrase.at)][outcome != "found"] += 1
    return [[*key, *counts] for key, counts in sorted(found.items())]


def run(home, recorder, options):
    home.only_one("phrases")
    now, period = now_ms(), home.period(recorder.build(), now_ms())
    days = finished_days(home, now + (options.unfinished and 86_400_000))
    if not days:
        raise Refusal("no_phrases")
    dice = random.Random(home.salt() + "".join(days))
    phrases, brief = draw(home, days, options.limit, dice)
    if not phrases:
        raise Refusal("one_language")
    judge = Judge(recorder, identities(home))
    # Used from here on, whatever happens: a run that is broken off cannot be
    # repeated until it looks better.
    home.append("results/phrases.jsonl", {"at": now, "period": period["n"], "days": days, "started": True, "brief": brief})
    with ThreadPoolExecutor(options.jobs) as pool:
        outcomes = list(pool.map(judge.judge, phrases))
    table = collections.Counter((p.language, p.kind, outcome) for p, outcome in zip(phrases, outcomes))
    home.append("results/phrases.jsonl", {
        "at": now_ms(), "period": period["n"], "days": days, "table": [[*key, count] for key, count in sorted(table.items())],
        "clusters": clusters(phrases, outcomes), "hits": sum(p.hits for p in phrases), "strange": sum(p.strange for p in phrases),
        "ranked": sum(p.rank is not None for p in phrases), "first": sum((p.rank or FIRST + 1) <= FIRST for p in phrases)})
    home.append(PRIVATE, {"at": now, "period": period["n"], "phrases": [
        [p.key, day_of(p.at), p.at, p.kind, p.language, p.words, outcome]
        for p, outcome in zip(phrases, outcomes) if outcome != "found"]})
    total = collections.Counter(outcomes)
    missed = sum(total[reason] for reason in MISSES)
    if period["n"] > 1:
        say("rerun", period=period["n"])
    say("phrases_run", count=len(phrases), found=total["found"], masked=total["masked"], missed=missed)
    for reason in MISSES:
        if total[reason]:
            say("miss", reason=reason, count=total[reason])
    if strange := sum(p.strange for p in phrases):
        say("strange", count=strange)
    say("brief", count=brief)


def to_review(home, number):
    """Phrases of this period under a mask that the examiner cannot explain,
    and that the owner has not judged yet."""
    judged = {tuple(row["phrase"]) for row in home.rows("results/review.jsonl")}
    return [tuple(phrase) for row in home.rows(PRIVATE) if row.get("period") == number
            for phrase in row["phrases"] if phrase[-1] == "overmasked" and tuple(phrase) not in judged]


def review(home, _, options):
    """Shows the owner each of those phrases, and takes a word for an answer."""
    if not options.answer and not sys.stdin.isatty():
        raise Refusal("no_terminal")
    periods = home.periods()
    phrases = to_review(home, periods[-1]["n"]) if periods else []
    say("review", count=len(phrases))
    secret = 0
    for phrase in phrases:
        # Shown to the person at the terminal, like the questions of `ask`.
        answer = options.answer(phrase[-2]) if options.answer else input(f"\n{phrase[-2]}\n? ")
        if answer.strip().casefold() in ("y", "yes", "はい", "n", "no", "いいえ"):
            is_secret = answer.strip().casefold() in ("y", "yes", "はい")
            secret += is_secret
            home.append("results/review.jsonl", {"period": periods[-1]["n"], "phrase": phrase, "secret": is_secret})
    say("reviewed", count=secret)
