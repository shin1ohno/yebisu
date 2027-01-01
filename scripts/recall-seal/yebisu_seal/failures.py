"""What had to go wrong, and whether anybody looked while it did.

A failure proves something about the recorder only when output was compared
shortly before and after it, on several terminals. A note that it happened,
or a failure while nothing was compared, counts as not tried.
"""

import collections

TERMINALS = 3
BEFORE, AFTER = 120_000, 300_000  # milliseconds: what counts as shortly
NEAR = 5_000  # milliseconds that the moments of a failure may be off
SETTLED = 60_000  # a recorder may need this long to be whole again
NOTED = 600_000  # how far a person's note may be from what it is about
OURS = ("own_link",)


class Known:
    """The failures of one period."""

    def __init__(self, home, begin, end):
        self.rows = [row for row in home.rows("watch/failures.jsonl")
                     if begin <= row["until"] and row["at"] < end and row["kind"] not in OURS]

    def explain(self, gap):
        """Whether the gap lies within a failure that we saw ourselves. One
        that only touches it is no excuse for the rest."""
        return any(gap.lies_in(row["at"] - SETTLED - NEAR, row["until"] + SETTLED)
                   for row in self.rows if not row.get("noted"))

    def away(self, first, last):
        """Whether the recorder was not there from one moment to the other. Of a
        brief failure only the minute is known in which it was."""
        return any(row["at"] - NEAR <= first and last <= row["until"] + NEAR
                   for row in self.rows if row["kind"] in ("recorder_down", "reboot") and not row.get("brief"))


class Evidence:
    """Moments at which a terminal's output was found in the recording."""

    def __init__(self):
        self.spans = collections.defaultdict(list)  # terminal -> (first, last)
        self.cores, self.breaks = {}, []

    def found(self, key, core, first, last):
        self.spans[key].append((first, last))
        self.cores[key] = core

    def interruption(self, moments):
        """Moments at which the recorder's own stream of a program began anew."""
        self.breaks += moments

    def _within(self, core, first, last):
        return {key for key, spans in self.spans.items() if (core is None or self.cores[key] == core)
                and any(begin <= last and first <= end for begin, end in spans)}

    def terminals(self, row, others):
        """How many terminals were compared before and after a failure."""
        first, last, core = row["at"], row["until"], row.get("core")
        if row.get("noted"):
            # A person says that the connection broke, and cannot know when.
            # The recording has to show an interruption that nothing explains.
            near = [at for at in self.breaks if abs(at - first) <= NOTED and not any(
                other["at"] - SETTLED <= at <= other["until"] + SETTLED for other in others)]
            if not near:
                return 0
            first = last = min(near, key=lambda at: abs(at - row["at"]))
        before = self._within(core, first - BEFORE, first + NEAR)
        after = self._within(core, last - NEAR, last + AFTER)
        # A reboot ends every program, so new ones have to show the rest.
        return min(len(before), len(after)) if row["kind"] == "reboot" else len(before & after)


def judged(known, evidence):
    """`[kind, moment, noted, terminals]` for every failure."""
    seen = [row for row in known.rows if not row.get("noted")]
    return [[row["kind"], row["at"], bool(row.get("noted")), evidence.terminals(row, seen)] for row in known.rows]


def tried(rows):
    """`{kind: (tried, seen, noted)}` from what `judged` returned."""
    counts = collections.defaultdict(lambda: [0, 0, 0])
    for kind, _, noted, terminals in rows:
        counts[kind][0] += terminals >= TERMINALS
        counts[kind][1] += 1
        counts[kind][2] += noted
    return {kind: tuple(numbers) for kind, numbers in counts.items()}
