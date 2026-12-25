"""`score`: one table and one JSON with every number, how large its sample is,
its 95% interval, and whether it proves or refutes a goal.

pass: the whole interval is on the good side of the goal. fail: the whole
interval is on the bad side. Anything else is not enough data. A goal about
"every" or "none" is refuted by one case and needs its full sample to pass.
The rows of the recording itself are in `recorded`.
"""

import collections
import math
import statistics

from . import examiner, stats
from .ask import MINUTE
from .load import change
from .recorded import recording
from .say import ABOUT, HEADINGS, KINDS, LANGUAGES, MISSES, REASONS, ROWS, filled, say, say_json
from .table import Table
from .watch import watched_hours

RIGHT, FOUND = 95.0, 99.9
EACH_ABOUT = 15  # questions about failures, and about open work
SLOWER = 2.0  # percent: more would be an effect one can measure
CPU, MEMORY, TERMINALS = 2.0, 200.0, 20
MASKED_MOST = 1.0  # percent of the phrases
EACH_KIND = 50
TOLD_MOST = 25.0  # percent of the report's lines that nobody else can confirm
LINES, RESULTS, CHANCES = 100, 1000, 20  # report lines, search results, runs: below that a "none" proves nothing
PHRASE_TERMINALS, PHRASE_DAYS = 20, 5


def asked(table, started, rows):
    """Every night that was begun counts, answered or not."""
    answers = {row["night"]: row for row in rows}
    begun = {row["night"]: row for row in [*rows, *started]}
    for by in ("person", "program"):
        mine = [row for row in begun.values() if row["by"] == by]
        if not mine and by == "program":
            continue
        clusters, slow, kinds = [], 0, collections.defaultdict(lambda: [0, 0])
        for row in mine:
            answer = answers.get(row["night"], {})
            good = answer.get("good", {})
            if answer.get("minute", 0) > MINUTE or answer.get("seconds", 0) > MINUTE:
                slow, good = slow + sum(good.values()), {}
            clusters.append((sum(good.values()), row["asked"]))
            for kind, count in row["kinds"].items():
                kinds[kind][0] += good.get(kind, 0)
                kinds[kind][1] += count
        abandoned = sum(row["night"] not in answers for row in mine)
        about = {name: [sum(kinds[kind][n] for kind in of if kind in kinds) for n in (0, 1)] for name, of in ABOUT.items()}
        if by == "program":
            table.share(by, *map(sum, zip(*clusters)), "answers")
            continue
        lacking = {name: about[name][1] for name in ("failures", "open")}
        blocked = ("about", {**lacking, "need": EACH_ABOUT}) if min(lacking.values()) < EACH_ABOUT else ("", {})
        told = ("too_slow", {"count": slow}) if slow else (
            "abandoned", {"nights": len(mine), "abandoned": abandoned}) if abandoned else (
            "terminals_nights", {"nights": len(mine)})
        table.grouped(by, clusters, "answers", RIGHT, blocked, told)
        for name, (right, count) in about.items():
            if count:
                table.share("person_" + name, right, count, "answers")


def reports(table, started, rows):
    """Every line of every scored report was opened, so this is no sample."""
    total = collections.Counter()
    for row in rows:
        total.update({name: number for name, number in row.items() if name in (
            "rows", "opened", "told", "dropped", "malformed", "unlike", "gaps", "failures")})
    read = {row["night"] for row in rows if row["read"]}
    # A night that nobody finished says nothing about the report it had.
    unread = len({row["night"] for row in rows} - read)
    lines = total["rows"] + total["dropped"] + total["malformed"]
    table.share("evidence", total["opened"], lines, "lines")
    row = table.rows[-1]
    row.update(goal=100, verdict="pass")
    if total["opened"] < lines or unread:
        row.update(verdict="fail", reason="report_bad", numbers={
            "dropped": total["dropped"], "malformed": total["malformed"], "nights": unread})
    elif lines < LINES:
        row.update(verdict="not enough data", reason="more" if lines else "none",
                   numbers={"need": LINES, "have": lines} if lines else {})
    elif 100 * total["told"] > TOLD_MOST * lines:
        row.update(verdict="not enough data", reason="told_most", numbers={"percent": round(100 * total["told"] / lines, 1)})
    table.share("told", total["told"], lines, "lines")
    left_out = {name: total[name] for name in ("gaps", "failures", "unlike")}
    table.none("honest", sum(left_out.values()), lines, "lines", LINES, ("report_hides", left_out))


def phrases(table, rows, reviews=()):
    counts, clusters, total = collections.Counter(), collections.defaultdict(lambda: [0, 0]), collections.Counter()
    for row in rows:
        for language, kind, outcome, count in row.get("table", ()):
            counts[language, kind, outcome] += count
        for key, day, found, missed in row.get("clusters", ()):
            clusters[key, day][0] += found
            clusters[key, day][1] += missed
        total.update({name: row.get(name, 0) for name in ("hits", "strange", "ranked", "first")})
    for row in reviews:
        if row["secret"]:
            # The owner says that this mask is right.
            key, day, _, kind, language, _, _ = row["phrase"]
            counts[language, kind, "overmasked"] -= 1
            counts[language, kind, "masked"] += 1
            clusters[key, day][1] -= 1

    def of(languages=LANGUAGES, kinds=KINDS):
        some = {outcome: sum(counts[language, kind, outcome] for language in languages for kind in kinds)
                for outcome in ("found", "masked", *MISSES)}
        return some["found"], sum(some[miss] for miss in MISSES), some["masked"]

    found, missed, masked = of()
    count, everything = found + missed, found + missed + masked
    japanese = sum(of(("japanese",))[:2])
    masked_percent = 100 * masked / everything if everything else 0
    terminals, days = {key for key, _ in clusters}, {day for _, day in clusters}
    blocked = ("", {})
    if masked_percent > MASKED_MOST:
        blocked = "too_masked", {"percent": round(masked_percent, 2)}
    elif abs(japanese - count / 2) > count / 100 + 1:
        blocked = "half", {}
    elif any(sum(of(kinds=(kind,))[:2]) < EACH_KIND for kind in KINDS):
        blocked = "kinds", {"need": EACH_KIND}
    elif len(terminals) < PHRASE_TERMINALS or len(days) < PHRASE_DAYS:
        blocked = "clusters_few", {"need": PHRASE_TERMINALS, "days": PHRASE_DAYS, "terminals": len(terminals), "have": len(days)}
    told = "clusters", {"terminals": len(terminals), "days": len(days)}
    table.grouped("phrases", [(good, good + bad) for good, bad in clusters.values()], "phrases", FOUND, blocked, told)
    for language in LANGUAGES:
        table.share("phrases_" + language, *_two(of((language,))), "phrases")
    for kind in KINDS:
        table.share("phrases_" + kind, *_two(of(kinds=(kind,))), "phrases")
    table.share("phrases_all", found, everything, "phrases")
    table.share("masked", masked, everything, "phrases")
    table.none("strange", total["strange"], total["hits"], "results", RESULTS)
    table.share("first", total["first"], total["ranked"], "phrases")
    table.rows[-1].update(reason="duplicates" if total["first"] < total["ranked"] else "")
    return {reason: sum(counts[language, kind, reason] for language in LANGUAGES for kind in KINDS) for reason in MISSES}


def _two(counted):
    found, missed, _ = counted
    return found, found + missed


def effect(table, rows, sizes, readings, probe=()):
    by_kind = {kind: [row for row in rows if row["kind"] == kind] for kind in ("agent", "flat")}
    # Runs without any recorder and runs with a paused one do not mix.
    stopped = [row for row in by_kind["agent"] if row.get("how") == "stopped"]
    agents = stopped or by_kind["agent"]
    if agents:
        middle, low, high = change(agents)
        verdict, reason = "not enough data", "wide"
        if low > 0 and high >= SLOWER:
            verdict, reason = "fail", ""
        elif not stopped:
            reason = "paused_only"
        elif high < SLOWER:
            verdict, reason = "pass", "small_effect" if low > 0 else ""
        table.add("slower", middle, SLOWER, "%", len(agents), "pairs", (low, high), verdict, reason)
        extra = [(row["on"]["cpu_ms"] - row["off"]["cpu_ms"]) / 10 / row["off"]["seconds"] for row in agents]
        middle, low, high = stats.mean(extra)
        table.add("core_cpu", middle, None, "%", len(agents), "pairs", (low, high))
    else:
        table.add("slower", None, SLOWER, "%", verdict="not enough data", reason="none")
    if by_kind["flat"]:
        middle, low, high = change(by_kind["flat"])
        table.add("flat_out", middle, None, "%", len(by_kind["flat"]), "pairs", (low, high), reason="contract_cost")
    looks = len(rows) + len(sizes)
    changed = sum(row["on"]["resized"] + row["on"]["winches"] for row in rows) + sum(row["resized"] for row in sizes)
    table.none("sizes", changed, looks, "chances", CHANCES)
    stops = sorted(row["slowest_us"] / 1000 for row in probe if "slowest_us" in row)
    if stops:
        table.add("stall", stops[len(stops) * 99 // 100], None, "ms", len(stops), "readings")
    budget(table, readings)


def budget(table, readings):
    shares, memory, live = [], [], []
    for before, row in zip(readings, readings[1:]):
        if row.get("recorder") and before.get("recorder") and row["pid"] == before["pid"]:
            took = row["at"] - before["at"]
            if 0 < took <= 180_000:
                shares.append(100 * max(0, row["recorder"][0] - before["recorder"][0]) / took)
                memory.append(row["recorder"][1])
                live.append(sum(core["live"] for core in row["cores"]))
    for name, values, goal, unit in (("recorder_cpu", shares, CPU, "%"), ("recorder_memory", memory, MEMORY, "MB")):
        if not values:
            table.add(name, None, goal, unit, verdict="not enough data", reason="none")
            continue
        # Processor time is a mean; memory has to be there at its peak.
        value, terminals = (statistics.fmean(values) if name == "recorder_cpu" else max(values)), statistics.median(live)
        verdict = "fail" if value > goal else "pass" if terminals >= TERMINALS else "not enough data"
        lacking = verdict == "not enough data"
        table.add(name, value, goal, unit, len(values), "readings", verdict=verdict, reason="terminals" if lacking else "",
                  **({"need": TERMINALS, "have": terminals} if lacking else {}))


def build(home, number):
    """The table of one period, and what else belongs to its score."""
    periods = home.periods()
    begin = next((row["from"] for row in periods if row["n"] == number), 0)
    end = next((row["from"] for row in periods if row["n"] == number + 1), math.inf)

    def mine(name):
        return [row for row in home.rows(name) if row.get("period") == number]

    def during(name):
        return [row for row in home.rows(name) if begin <= row["at"] < end]

    table, readings = Table(), mine("watch/readings.jsonl")
    hours, started = watched_hours(readings), mine("results/started.jsonl")
    asked(table, started, mine("results/ask.jsonl"))
    reports(table, started, mine("results/evidence.jsonl"))
    runs = mine("results/phrases.jsonl")
    misses = phrases(table, runs, mine("results/review.jsonl"))
    recording(table, mine("results/compare.jsonl"), hours)
    effect(table, mine("results/load.jsonl"), during("watch/sizes.jsonl"), readings, during("watch/probe.jsonl"))
    broken_off = sum(1 for row in runs if "started" in row) - sum(1 for row in runs if "table" in row)
    return table.rows, misses, hours, broken_off


def result_of(rows):
    verdicts = {row["verdict"] for row in rows} - {"no goal"}
    return "some_fail" if "fail" in verdicts else "undecided" if "not enough data" in verdicts else "all_pass"


def score(home, now=None):
    periods = home.periods()
    if periods and now is not None and periods[-1].get("examiner") != examiner.digest():
        # Another examiner than the one that watched: what the old one
        # collected is not judged by rules that somebody changed since.
        home.period(None, now)
        periods = home.periods()
        say("new_period", period=periods[-1]["n"])
    number = periods[-1]["n"] if periods else 0
    rows, misses, hours, broken_off = build(home, number)
    earlier = [result_of(build(home, row["n"])[0]) for row in periods[:-1]]
    generated = home.generated()
    if generated:
        for row in rows:
            row["would_be"], row["verdict"] = row["verdict"], "generated"
    return {
        "generated": generated, "period": number, "examiner": examiner.short(), "hours": round(hours, 1), "rows": rows,
        "misses": misses, "broken_off": broken_off, "chosen_late": sum(
            1 for row in home.rows("results/started.jsonl") if row["period"] == number and not row.get("before", True)),
        "earlier": {"have": len(earlier), "failed": earlier.count("some_fail")}, "unread": home.damaged(),
        "result": "not_judged" if generated else result_of(rows)}


def number(value, unit):
    if value is None:
        return "-"
    text = f"{value:,.3f}".rstrip("0").rstrip(".") if isinstance(value, float) else f"{value:,}"
    return f"{text} {unit}".rstrip()


def show(result):
    if result["generated"]:
        say("generated")
    print(HEADINGS["title"].format(period=int(result["period"]), hours=float(result["hours"])))
    say("examiner", digest=result["examiner"])
    lines = [HEADINGS["columns"]]
    for row in result["rows"]:
        unit = row["unit"]
        interval = "-" if row["low"] is None and row["high"] is None else (
            f"{number(row['low'], '')} to {number(row['high'], unit)}")
        lines.append((ROWS[row["id"]], number(row["value"], unit), number(row["goal"], unit),
                      number(row["sample"], row["of"] if row["sample"] else ""),
                      interval, row.get("would_be", row["verdict"])))
    widths = [max(len(line[column]) for line in lines) for column in range(len(lines[0]))]
    for line, row in zip(lines, [None, *result["rows"]]):
        print("  ".join(cell.ljust(size) for cell, size in zip(line, widths)).rstrip())
        if row and row["reason"]:
            print("      " + filled(REASONS[row["reason"]], row["numbers"]))
    for reason, count in result["misses"].items():
        if count:
            say("miss", reason=reason, count=count)
    for name in ("broken_off", "chosen_late", "unread"):
        if result[name]:
            say(name, count=result[name])
    phrases_row = next(row for row in result["rows"] if row["id"] == "phrases")
    if phrases_row["sample"] < stats.needed_always(FOUND / 100):
        say("need", goal=FOUND, count=stats.needed_always(FOUND / 100), have=phrases_row["sample"])
    if result["earlier"]["have"]:
        print(filled(HEADINGS["earlier"], {"count": result["earlier"]["have"], "failed": result["earlier"]["failed"]}))
    print(HEADINGS[result["result"]])


def run(home, options, now):
    result = score(home, now)
    if options.json:
        say_json(result)
    else:
        show(result)
    return {"all_pass": 0, "some_fail": 1, "undecided": 3, "not_judged": 3}[result["result"]]
