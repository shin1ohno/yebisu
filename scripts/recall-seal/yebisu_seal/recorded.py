"""The rows of the score about the recording itself."""

import collections
import math

from . import failures, stats
from .say import FAILURES

HOURS = 168
GAPS_MOST = 1.0  # in seven days of one terminal: the interval has to stay below it
CAPTURED_TERMINALS, CAPTURED_BYTES = 5, 10_000_000
# A row about "none" or "every" proves nothing until so many were looked at.
SCREENS, SECRETS, KNOWN_TERMINALS, SHORT_PROGRAMS = 1000, 50, 10, 100
DECLARED_MOST = 0.1  # percent of the time and of the output, when nothing failed
OVERMASKED_MOST = 0.1  # percent of the output
MOVING_MOST, SCREENS_DECLARED_MOST = 10.0, 1.0  # percent of the screens
MOMENT, MOMENT_WORST = 1000, 5000  # milliseconds
TRIED = tuple(kind for kind in FAILURES if kind != "recorder_down")


def rate(events, hours):
    """Events in seven days, with the exact Poisson interval."""
    if not hours:
        return None, None
    tail = (1 - stats.LEVEL) / 2

    def at_most(k, mean):
        return sum(math.exp(i * math.log(mean) - mean - math.lgamma(i + 1)) if mean else float(i == 0) for i in range(k + 1))

    def solve(k, wanted):
        low, high = 0.0, 10.0 * (events + 1)
        for _ in range(100):
            middle = (low + high) / 2
            low, high = (middle, high) if at_most(k, middle) > wanted else (low, middle)
        return low

    least = solve(events - 1, 1 - tail) if events else 0.0
    return least * HOURS / hours, solve(events, tail) * HOURS / hours


def recording(table, rows, hours):
    total, screens, short, terminals = collections.Counter(), collections.Counter(), collections.Counter(), set()
    for row in rows:
        total.update(row["bytes"])
        screens.update(row["screens"])
        short.update(row["short"])
        terminals |= set(row["terminals"])
    # Every comparison looks at all of these again, so the last one counts.
    last = rows[-1] if rows else {"probe": {}, "roster": {}, "failures": [], "unread": 0, "bytes": {}}
    probe, roster = collections.Counter(last["probe"] | {"leaks": 0}), collections.Counter(last["roster"])
    leaked = sum(last["probe"].get("leaks", {}).values())
    # A recording that cannot be read now is a lost one, until it can.
    refused = last["bytes"].get("refused", 0) + probe["refused"] + short["refused"]
    compared = total["compared_ms"] / 3_600_000
    tried = failures.tried(last["failures"])

    gaps(table, total, probe, roster, short, refused, compared, len(terminals), hours, tried, last["unread"])
    table.none("roster", roster["absent"], roster["seen"], "terminals", KNOWN_TERMINALS)
    table.none("short", short["lost"] + short["absent"], short["programs"], "programs", SHORT_PROGRAMS)
    table.add("short_declared", short["declared"], None, "", short["programs"], "programs")
    table.add("probe", probe["lost"], 0, "", probe["lines"], "lines", verdict="fail" if probe["lost"] else "no goal")
    for kind in TRIED:
        good, seen, noted = tried.get(kind, (0, 0, 0))
        table.add("tried_" + kind, good, None, "", seen, "failures", reason="untried" if seen and not good else "by_hand" if noted
                  else "", **({"count": seen, "need": failures.TERMINALS} if seen and not good else {}))
    declared(table, total)
    output(table, rows, total)
    seen_screens(table, screens)
    table.none("secrets", leaked, probe["planted"], "secrets", SECRETS)


def gaps(table, total, probe, roster, short, refused, compared, terminals, hours, tried, unread):
    """The goal of the seven days, and everything that can stand in its way."""
    damaged, stretches = total["damaged"] + probe["damaged"], total["stretches"]
    lost_short = short["lost"] + short["absent"]
    interval = rate(stretches, compared) if compared else (None, None)
    # Without a gap this is the time for which one gap cannot be excluded.
    need = math.ceil(rate(0, 1)[1] / GAPS_MOST)
    verdict, reason, numbers = "pass", "", {}
    for bad, why in ((stretches, "stretches"), (roster["absent"], "absent"), (damaged, "damaged"), (refused, "refused"),
                     (lost_short, "short_lost"), (probe["lost"], "probe_lost")):
        if bad:
            verdict, reason, numbers = "fail", why, {"count": bad}
            break
    else:
        lacking = (
            (not total["equal"], "no_captures", {}),
            (unread, "unread", {"count": unread}),
            (hours < HOURS, "hours", {"have": round(hours, 1), "need": HOURS}),
            (interval[1] is None or interval[1] > GAPS_MOST, "terminal_hours", {"have": round(compared, 1), "need": need}),
            (terminals < CAPTURED_TERMINALS or total["equal"] < CAPTURED_BYTES, "compared_terminals",
             {"have": terminals, "need": CAPTURED_TERMINALS}),
            (total["unexplained"], "unexplained", {"count": total["unexplained"]}),
            (not all(tried.get(kind, (0,))[0] for kind in TRIED), "failures", {kind: tried.get(kind, (0,))[0] for kind in TRIED}),
            (not short["programs"] or not roster["seen"], "none", {}))
        for lacks, why, more in lacking:
            if lacks:
                verdict, reason, numbers = "not enough data", why, more
                break
    table.add("gaps", stretches + damaged + refused + roster["absent"] + lost_short, 0, "", round(compared, 1), "terminal hours",
              interval, verdict, reason, **numbers)


def declared(table, total):
    """A recorder that declares everything reports every gap, and is of no use."""
    hours = (total["compared_ms"] + total["declared_ms"]) / 3_600_000
    table.limited("declared", 100 * total["declared_ms"] / 3_600_000 / hours if hours else None, DECLARED_MOST,
                  round(hours, 1) if hours > 1 else hours, "terminal hours", HOURS)
    printed = sum(total[name] for name in ("equal", "masked", "overmasked", "missing", "different", "declared", "explained"))
    table.limited("declared_bytes", 100 * total["declared"] / printed if printed else None, DECLARED_MOST, printed, "bytes",
                  CAPTURED_BYTES)
    # No goal, but it must be seen: a recorder that fails all the time, or
    # that takes minutes to come back, loses it here.
    table.add("explained", 100 * total["explained"] / printed if printed else None, None, "%", printed, "bytes")


def output(table, rows, total):
    known = sum(total[name] for name in ("equal", "masked", "overmasked", "missing", "different"))
    table.none("bytes", total["missing"] + total["different"], known, "bytes", CAPTURED_BYTES)
    table.none("extra", total["extra"], known, "bytes", CAPTURED_BYTES)
    table.add("recovered", total["recovered"], None, "", known, "bytes")
    table.limited("overmasked", 100 * total["overmasked"] / known if known else None, OVERMASKED_MOST, known, "bytes",
                  CAPTURED_BYTES)
    moment(table, [(row["lag99"], row["lagmax"]) for row in rows if row["lag99"] is not None], known)


def moment(table, lags, known):
    """How far the recorded moments are from ours."""
    if not lags:
        table.add("moment", None, MOMENT, "ms", verdict="not enough data", reason="none")
        return
    usual, worst = (max(part) for part in zip(*lags))
    verdict = "fail" if usual > MOMENT or worst > MOMENT_WORST else "pass" if known >= CAPTURED_BYTES else "not enough data"
    if verdict == "not enough data":
        reason, numbers = "more", {"need": CAPTURED_BYTES, "have": known}
    else:
        reason, numbers = "furthest", {"count": worst}
    table.add("moment", usual, MOMENT, "ms", known, "bytes", verdict=verdict, reason=reason, **numbers)


def seen_screens(table, screens):
    good = screens["equal"] + screens["masked"]
    bad = sum(screens[name] for name in ("different", "blank", "absent", "refused"))
    everything = good + bad + screens["moving"] + screens["declared"]
    table.share("screens", good, good + bad, "screens")
    verdict, reason, numbers = "fail" if bad else "pass", "", {}
    if not bad and good < SCREENS:
        verdict, reason, numbers = "not enough data", "more" if good else "none", {"need": SCREENS, "have": good} if good else {}
    for name, most, why in (("moving", MOVING_MOST, "too_moving"), ("declared", SCREENS_DECLARED_MOST, "too_declared")):
        if not bad and 100 * screens[name] > most * everything:
            # What was left out must not be what would have failed.
            verdict, reason, numbers = "not enough data", why, {"percent": round(100 * screens[name] / everything, 1)}
    table.rows[-1].update(goal=100, verdict=verdict, reason=reason, numbers=numbers)
    table.share("moving", screens["moving"], everything, "screens")
    size = screens["characters"]
    table.limited("screens_masked", 100 * screens["hidden"] / size if size else None, OVERMASKED_MOST, size, "characters",
                  SCREENS * 100)
