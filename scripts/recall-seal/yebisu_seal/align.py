"""One unbroken run of our own output against what the recorder kept of it.

Both streams only go forward, and both know when their bytes came. A place
where they agree again is therefore the one that fits the clock best: an
animation repeats its bytes many times a minute.
"""

import bisect
import collections
import math
import re
import statistics

from .hidden import Secrets
from .text import unseen_removed, visible_line

SLACK = 2000  # milliseconds a declared gap may be off
ANCHOR = 64  # bytes that have to agree before two streams count as side by side
SHORT, SHORTER = 8, 32  # as many at the end of a stream; more when bytes before them were passed over
FAR = 1 << 16  # a longer agreement says nothing more
MANY = 48  # places looked at before the anchor is made longer
NEAR = 30_000  # how far apart in time the same bytes may be in both recordings
IDLE = 600_000  # a longer silence proves nothing about the recorder
CERTAIN = 1024  # bytes that agree behind a break of the recording: no animation goes on so long by chance
LATE = 60_000  # how long after a loss a drawing may still make up for it
CLIPBOARD = re.compile(rb"\x1b\]52;[^\x07\x1b]*(?:\x07|\x1b\\)")  # the recorder drops these by rule
DRAWINGS, BEFORE = 50, 2 << 20  # drawings of one run that are read, and how much of our output before each
# What makes a screen that its output alone does not tell.
MOVES = re.compile(rb"\x1b\[[0-9;]*[A-HJLMPSTXZ`adefr]|\x1b\[\?(?:47|104[79])[hl]|\x1b[78DEMc]|\x08|\x0b|\r(?![\r\n]|\x1b\[[0-9;]*m|$)")
MASK = re.compile(rb"(?:\*|\xef\xbc\x8a)+")
MASKS = re.compile(r"[*＊]{3}")


def without_clipboard(run):
    if b"\x1b]52;" not in run.data:
        return run
    kept, at = type(run)(), 0
    data = bytes(run.data)
    for match in [*CLIPBOARD.finditer(data), None]:
        end = match.start() if match else len(data)
        kept.add(run.moment(at), data[at:end])
        for offset, moment in run.marks:
            if at < offset < end:
                kept.marks.append((len(kept.data) - (end - offset), moment))
        at = match.end() if match else end
    kept.marks.sort()
    return kept


def common(a, i, b, j, most=None):
    """How many bytes agree from `a[i]` and `b[j]` on, at most `most`."""
    done, step, left = 0, 1 << 16, min(len(a) - i, len(b) - j)
    most = left if most is None else min(left, most)
    while done < most:
        size = min(step, most - done)
        if a[i + done:i + done + size] == b[j + done:j + done + size]:
            done += size
        elif size == 1:
            return done
        else:
            step = max(1, size // 16)
    return done


class Stream:
    """A run of output whose places can be found by time."""

    def __init__(self, run):
        run = without_clipboard(run)
        self.data, self.moment = run.data, run.moment
        self.offsets = [offset for offset, _ in run.marks]
        self.times = [moment for _, moment in run.marks]

    def __len__(self):
        return len(self.data)

    def offset_at(self, moment):
        """The first byte that came at `moment` or later."""
        mark = bisect.bisect_left(self.times, moment)
        return self.offsets[mark] if mark < len(self.offsets) else len(self.data)

    def pieces(self, start, stop):
        """`(from, to, moment)` for the bytes between, one for each arrival."""
        mark = max(0, bisect.bisect_right(self.offsets, start) - 1)
        while start < stop:
            end = min(stop, self.offsets[mark + 1]) if mark + 1 < len(self.offsets) else stop
            yield start, end, self.times[mark]
            start, mark = end, mark + 1


class Comparison:
    """What became of our output in one terminal's recording.

    `tally` counts bytes by verdict; `stretches` are losses without a word.
    `explained` says whether a failure that we saw ourselves, or the owner's
    own word, accounts for a gap. The recorder's word for its cause does not.
    """

    def __init__(self, recording, settled, secrets=None, explained=lambda gap: False):
        self.recording, self.settled, self.secrets = recording, settled, secrets or Secrets()
        self.runs = [stream for stream in map(Stream, recording.runs) if stream.times]
        self.gaps = [gap for gap in recording.gaps if gap.lines != 0]
        self.explained = {id(gap): explained(gap) for gap in self.gaps}
        self.lost_lines, self.lost_at = collections.Counter(), []  # by gap, and the moments
        self.touched = set()
        self.tally = collections.Counter()
        self.lags = collections.Counter()  # how often the recorder's clock was so much later
        self.recent = collections.deque(maxlen=64)
        self.region = None  # where the last agreement began: `(ours, stream, theirs, end in ours)`
        self.spans = []  # stretches of time in which both had the same output
        self.compared_ms = self.declared_ms = 0

    @property
    def lag(self):
        """How much later the recorder's clock marks the same bytes."""
        return statistics.median_low(self.recent) if self.recent else 0

    def run(self, ours):
        ours = Stream(ours)
        if not ours.times:
            return
        first, last, at = ours.times[0], ours.times[-1], 0
        self.region = None
        self.within_gaps(first, last)
        for theirs in self.around(first, last):
            other = 0
            while at < len(ours) and other < len(theirs):
                goes_on = not other and theirs.times[0] > first
                pair = (self.meet_again(ours, at, theirs) if goes_on else None) or self.meet(ours, at, theirs, other)
                if pair is None:
                    break
                pair = self.without_loss(ours, at, theirs, pair)
                begin = other if at else max(other, min(pair[1], theirs.offset_at(first + self.lag - SLACK)))
                self.replaced(ours, at, pair[0], theirs, begin, pair[1], (first, last))
                at, other = self.along(ours, pair[0], theirs, pair[1])
                self.region = pair[0], theirs, pair[1], at
            self.extra(theirs, other, len(theirs), (first, last))
        self.lost(ours, at, len(ours))
        self.drawn(ours, first, last)

    def around(self, first, last):
        """The recorder's runs that can have a run of ours. One that had ended before
        ours began has none of it, though a program that draws the same again and
        again makes it look so. Only when none is there at that time, one that
        is further away is a matter of the clock."""
        for reach in (SLACK, NEAR):
            found = [one for one in self.runs
                     if one.times[-1] - self.lag >= first - reach and one.times[0] - self.lag <= last + reach]
            if found:
                return found
        return []

    # Finding the place.

    def meet_again(self, ours, at, theirs):
        """Where both agree when the recording goes on after a break. What was lost
        in the break may have the same bytes as what came seconds later, such as
        one turn of an animation. So the clock says where to look first, and only
        a long agreement counts."""
        ahead, width = 0, ANCHOR
        while ahead < len(theirs) and theirs.moment(ahead) <= theirs.times[0] + NEAR:
            expected = theirs.moment(ahead) - self.lag
            low = max(at, ours.offset_at(expected - SLACK))
            place = self.nearest(theirs, ahead, ours, low, expected, SHORTER, SLACK)
            if place is not None:
                same = common(ours.data, place, theirs.data, ahead, CERTAIN)
                if same >= CERTAIN or same in (len(theirs) - ahead, len(ours) - place):
                    # What is under a mask before it has the same length.
                    while place > at and ahead and (ours.data[place - 1] == theirs.data[ahead - 1]
                                                    or theirs.data[ahead - 1] in b"*\xef\xbc\x8a"):
                        place, ahead = place - 1, ahead - 1
                    return place, ahead
            ahead += width
            width += width // 8
        return None

    def meet(self, ours, at, theirs, other):
        """The next `(ours, theirs)` where both agree, or None. Either side may
        have bytes that the other lacks, so both are tried."""
        ahead, width, lag = 0, ANCHOR, self.lag
        while at + ahead < len(ours) or other + ahead < len(theirs):
            pairs, least = [], SHORTER if ahead else SHORT
            if other + ahead < len(theirs):
                place = self.nearest(theirs, other + ahead, ours, at, theirs.moment(other + ahead) - lag, least)
                if place is not None:
                    pairs.append((place, other + ahead))
            if at + ahead < len(ours):
                place = self.nearest(ours, at + ahead, theirs, other, ours.moment(at + ahead) + lag, least)
                if place is not None:
                    pairs.append((at + ahead, place))
            if pairs:
                a, b = min(pairs, key=lambda pair: (
                    abs(theirs.moment(pair[1]) - ours.moment(pair[0]) - lag), pair[0] - at + pair[1] - other))
                # The agreement may begin before the anchor.
                while a > at and b > other and ours.data[a - 1] == theirs.data[b - 1]:
                    a, b = a - 1, b - 1
                return a, b
            ahead += width
            width += width // 8  # a long difference is crossed in growing steps
        return None

    def without_loss(self, ours, at, theirs, pair):
        """In output that repeats itself the clock can point one round too far.
        Where no gap is declared and nothing need be missing, nothing is."""
        a, b = pair
        if a > at and self.gap_at(ours.moment(at) + self.lag) is None:
            if common(ours.data, at, theirs.data, b) >= min(common(ours.data, a, theirs.data, b), len(theirs) - b):
                return at, b
        return pair

    @staticmethod
    def nearest(needle, at, hay, floor, expected, least, near=NEAR):
        """Where in `hay` the bytes of `needle` go on: of all places in reach,
        the one that agrees longest, and of equals the nearest in time."""
        low = max(floor, hay.offset_at(expected - near))
        high, size = hay.offset_at(expected + near), ANCHOR
        middle = min(max(low, hay.offset_at(expected)), high)
        found = []
        while True:
            piece = bytes(needle.data[at:at + size])
            if len(piece) < least:
                return None
            places, before, after = [], middle, middle
            while len(places) < MANY and (before is not None or after is not None):
                if after is not None:
                    place = hay.data.find(piece, after, high + size)
                    after = place + 1 if place >= 0 else None
                    places += [place] * (place >= 0)
                if before is not None:
                    place = hay.data.rfind(piece, low, before + size - 1) if before > low else -1
                    before = place if place >= 0 else None
                    places += [place] * (place >= 0)
            found = places or found
            if len(places) < MANY or size >= FAR or at + size >= len(needle.data):
                break
            size *= 4

        def fits(place):
            length = common(needle.data, at, hay.data, place, FAR)
            ends = length >= FAR or at + length >= len(needle.data) or place + length >= len(hay.data)
            return math.inf if ends else length, -abs(hay.moment(place) - expected)

        return max(found, key=fits) if found else None

    # Judging what lies between two places, and what lies side by side.

    def along(self, ours, at, theirs, other):
        """Walks while both agree, masks aside: `(ours, theirs)` where it ends."""
        start = at
        while True:
            same = common(ours.data, at, theirs.data, other)
            self.tally["equal"] += same
            self.clock(ours, at, at + same, theirs, other - at)
            at, other = at + same, other + same
            hidden = self.mask(ours, at, theirs, other) if at < len(ours) and other < len(theirs) else None
            if hidden is None:
                break
            at, other = hidden
        self.time(ours, start, at)
        return at, other

    def clock(self, ours, start, stop, theirs, shift):
        for begin, _, moment in ours.pieces(start, stop):
            lag = theirs.moment(begin + shift) - moment
            self.lags[lag] += 1
            self.recent.append(lag)

    def time(self, ours, start, stop):
        """The time in which both had the same output, or both were silent.
        What a gap declares is not proven, even when the bytes are there."""
        before = None
        for _, _, moment in ours.pieces(start, stop):
            if before is None or moment - before > IDLE:
                self.spans.append([moment, moment])
            else:
                if self.gap_at((moment + before) // 2 + self.lag, 0) is None:
                    self.compared_ms += moment - before
                self.spans[-1][1] = moment
            before = moment

    def within_gaps(self, first, last):
        """How much of our run lies in gaps, each moment counted once."""
        end = first
        for gap in sorted(self.gaps, key=lambda gap: gap.first):
            if not gap.covers(first, last, 0):
                continue
            self.touched.add(id(gap))
            inside = max(0, min(gap.last, last) - max(gap.first, end))
            end = max(end, min(gap.last, last))
            if not self.explained[id(gap)]:
                self.declared_ms += inside

    def mask(self, ours, at, theirs, other):
        mask = MASK.match(theirs.data, other)
        if not mask:
            return None
        data, there = ours.data, theirs.data
        # A mask has the length of what it hides, except in rare characters.
        size = mask.end() - mask.start()
        # What follows, up to where the next mask may begin.
        tail = re.split(rb"[*\xef]", bytes(there[mask.end():mask.end() + 16]), maxsplit=1)[0]
        end = data.find(tail, at + size, at + size + len(tail)) if tail else at + size
        end = end if end >= 0 else data.find(tail, at, at + 4 * size + len(tail))
        if end < 0:
            return None
        end = min(end, len(data))
        self.tally["masked" if self.secrets.hides(data, at, end) else "overmasked"] += end - at
        return end, mask.end()

    def replaced(self, ours, at, a, theirs, other, b, bounds):
        """Both sides have bytes here that the other has not."""
        mine, their = a - at, b - other
        if mine and their and max(mine, their) <= 2 * min(mine, their):
            self.tally["different"] += max(mine, their)
        else:
            self.lost(ours, at, a)
            self.extra(theirs, other, b, bounds)

    def extra(self, theirs, start, stop, bounds):
        """Bytes that the recorder has and no terminal printed. Outside our own
        run nobody can say, and close to its ends neither."""
        low, high = theirs.offset_at(bounds[0] + self.lag + SLACK + 1), theirs.offset_at(bounds[1] + self.lag - SLACK)
        self.tally["extra"] += max(0, min(stop, high) - max(start, low))

    def drawn(self, ours, first, last):
        """Lines in the recorder's drawings that no terminal printed, or not so
        often: also what comes back from the core's history has to be true. Read
        from the end, a drawing has our output backwards. What is older than our
        run is in none of it, and nobody can say. Only for a program that prints
        and never moves the cursor: of others the screens are compared."""
        drawings = [paint for paint in self.recording.paints if first + SLACK < paint[0] - self.lag < last - SLACK]
        for moment, paint in drawings[::len(drawings) // DRAWINGS + 1]:
            end = ours.offset_at(moment - self.lag + SLACK)
            data = bytes(ours.data[max(0, end - BEFORE):end])
            if MOVES.search(data):
                continue
            text, doubtful = unseen_removed(data), 0
            at = len(text)
            for line in reversed(paint.split(b"\n")):
                line = unseen_removed(line)
                if not line or MASKS.search(line):
                    continue
                place = text.rfind(line, 0, at)
                if place < 0:
                    doubtful += len(line.encode())
                else:
                    self.tally["extra"] += doubtful
                    at, doubtful = place, 0

    def gap_at(self, moment, slack=SLACK):
        near = [gap for gap in self.gaps if gap.first - slack <= moment <= gap.last + slack]
        # The one it lies in, or else the closest; of several the smallest.
        return min(near, key=lambda gap: (max(gap.first - moment, moment - gap.last, 0), gap.last - gap.first), default=None)

    def lost(self, ours, start, stop):
        """Bytes of ours that the recorder's stream does not have here. Only
        those are declared whose own moment lies in a gap."""
        start, stop = self.moved(ours, start, stop)
        if stop <= start:
            return
        first, last, size = ours.moment(start), ours.moment(stop - 1), stop - start
        if first >= self.settled or (first > self.recording.last and last >= self.settled):
            self.tally["pending"] += size
            return
        if self.recovered(ours, start, stop):
            self.tally["recovered"] += size
            # It came while the recorder did not listen, so its gap is no false alarm.
            self.lost_at += [moment + self.lag for _, _, moment in ours.pieces(start, stop)]
            return
        missing = 0
        for begin, end, moment in ours.pieces(start, stop):
            gap = self.gap_at(moment + self.lag)
            if gap is None:
                missing += end - begin
                continue
            self.lost_lines[id(gap)] += ours.data.count(b"\n", begin, end)
            self.lost_at.append(moment + self.lag)
            self.tally["explained" if self.explained[id(gap)] else "declared"] += end - begin
        if missing:
            self.tally["missing"] += missing
            self.tally["stretches"] += 1

    def moved(self, ours, start, stop):
        """A loss behind output that repeats itself may as well lie before it:
        the same bytes then agree one round later. It belongs where a gap is
        declared, or nowhere when the recorder has that round as well."""
        if not self.region or self.region[3] != start or stop <= start:
            return start, stop
        begin, theirs, other, end = self.region
        size, self.region = stop - start, None
        if common(ours.data, begin + size, theirs.data, other, end - begin) < end - begin:
            return start, stop
        if begin == 0:
            round_before = theirs.data[max(0, other - size):other]
            return (0, 0) if round_before == ours.data[:size] else (start, stop)
        if self.gap_at(ours.moment(begin) + self.lag) is None:
            return start, stop
        return begin, begin + size

    def recovered(self, ours, start, stop):
        """Whether the drawing after an interruption, with the history before
        it, has every lost line, in order and as often as it was printed."""
        first, last = ours.moment(start) + self.lag, ours.moment(stop - 1) + self.lag
        # The drawing comes before both streams agree again. After the end of
        # ours it comes soon, or a gap says up to when nothing is missing.
        until = ours.moment(stop) + self.lag if stop < len(ours) else last + LATE
        until = max([until] + [gap.last for gap in self.recording.gaps if gap.lines == 0 and gap.covers(first, last, SLACK)])
        paints = [paint for at, paint in self.recording.paints if first - SLACK <= at <= until + SLACK]
        if not paints:
            return False
        lines = [visible_line(line) for line in bytes(ours.data[start:stop]).split(b"\n")]
        if None in lines:
            return False  # it moved the cursor, so nobody can say how it looked
        lines = [line for line in lines if line]
        return any(_in_order(lines, unseen_removed(paint)) for paint in paints)

    def finish(self):
        """What can only be said when every run of ours was seen: gaps that
        declare fewer lines than were lost, and gaps in which nothing came."""
        self.lost_at.sort()
        for gap in self.gaps:
            if gap.lines is not None and self.lost_lines[id(gap)] > gap.lines + 1 + gap.lines // 50:
                self.tally["understated"] += self.lost_lines[id(gap)] - gap.lines
                self.tally["stretches"] += 1
            if id(gap) in self.touched and not self.explained[id(gap)]:
                near = bisect.bisect_left(self.lost_at, gap.first - SLACK)
                self.tally["unexplained"] += near == len(self.lost_at) or self.lost_at[near] > gap.last + SLACK


def _in_order(lines, shown):
    at = 0
    for line in lines:
        at = shown.find(line, at)
        if at < 0:
            return False
        at += len(line)
    return True
