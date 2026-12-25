"""Counts, times, and the page docs/bell-test-results.md."""

from __future__ import annotations

import math
from collections import Counter
from typing import Any, Iterable

Json = dict[str, Any]
TIMES = (
    ("asked_pushed", "The model's question complete -> push at Apple's stand-in", "sent", "pushed"),
    ("drawn_pushed", "Question drawn at the terminal -> push at Apple's stand-in", "drawn", "pushed"),
    ("pressed_resumed", "Answer leaves the phone -> its result is at the model", "pressed", "resumed"),
    ("pressed_told", "Answer leaves the phone -> the phone knows the outcome", "pressed", "told"),
    ("terminal_gone", "Enter at the terminal -> the phone's notice is withdrawn", "pressed", "gone"),
)


def percentile(values: list[float], share: float) -> float:
    """The smallest value that at least ``share`` of all values do not exceed."""
    ordered = sorted(values)
    return ordered[max(0, math.ceil(share * len(ordered)) - 1)]


def spread(values: list[float]) -> Json | None:
    if not values:
        return None
    return {"n": len(values), "median": percentile(values, 0.5), "p95": percentile(values, 0.95),
            "max": max(values), "min": min(values)}


def between(rows: Iterable[Json], start: str, end: str) -> list[float]:
    return [(row[end] - row[start]) / 1e6 for row in rows if row.get(start) and row.get(end)]


def timed(rows: list[Json]) -> dict[str, Json | None]:
    """In milliseconds. Races are left out: their times say who was first. So
    are questions that were held back on purpose."""
    fair = [row for row in rows if row["case"] != "race" and not row.get("held")]
    found = {}
    for name, _, start, end in TIMES:
        chosen = [row for row in fair if name == "terminal_gone" or row["by"] == "device" or start != "pressed"]
        if end == "resumed":  # Results of parallel calls travel together, after the last one.
            chosen = [row for row in chosen if not row.get("together")]
        if name == "drawn_pushed":
            # After typing, Claude Code keeps a dialog back for half a second.
            chosen = [row for row in chosen if not row["first"]]
        found[name] = spread(between(chosen, start, end))
    return found


CASES = {
    "kinds": "every kind of question, with every way to answer it",
    "measured": "ten different questions in one turn, answered 0.05 to 0.35 s after they were seen",
    "identical": "the same command again and again; while one is open, the phone also answers the one before",
    "terminal first": "Enter at the terminal, then a late answer from the phone",
    "race": "Enter and the phone within 40 ms",
    "two panes": "two agents ask the same at the same time and get opposite answers",
    "three at once": "three calls of one message ask at the same time and are answered in any order",
    "stopped by SIGTERM": "yebisu-bell stops while a question waits, and later starts again",
    "stopped by SIGKILL": "the same without a warning",
    "restarted while a question waits": "the phone hears again that the agent waits; the terminal answers",
    "somebody at the terminal": "`present_delay_seconds = 3`: pushed later, or not at all",
    "without Herdr": "Claude Code in a plain terminal",
    "program deleted": "the entries in Claude Code's settings point to a program that is gone",
    "hooks uninstalled": "after `yebisu-bell hooks uninstall`",
}
WANTED = ("wait", "push_sent", "push_result", "answer_received", "committed", "handed_over", "answer_decided", "resolved")


def recorded(rows: list[Json], record: list[Json]) -> tuple[list[float], list[str]]:
    """From the host record: ``answer_received`` -> result at the model (ms),
    and what is missing in the record of a question that a device answered."""
    lines: dict[str, dict[str, Json]] = {}
    pushes: dict[str, str] = {}
    for line in record:
        if line["event"] == "push_sent":
            pushes[line["push"]] = line["question"]
        question = line.get("question") or pushes.get(line.get("push", ""))
        if question:
            lines.setdefault(question, {}).setdefault(line["event"], line)
    times, missing = [], []
    for row in rows:
        if row["by"] != "device" or row["case"] == "race" or not row.get("question"):
            continue
        events = lines.get(row["question"], {})
        missing += [f"{row['case']}: {event}" for event in WANTED if event not in events]
        if events.get("handed_over", {}).get("result", "applied") != "applied":
            missing.append(f"{row['case']}: handed_over says {events['handed_over']['result']}")
        if "answer_received" in events and row.get("resumed") and not row.get("together"):
            times.append(row["resumed"] / 1e6 - events["answer_received"]["at_ms"])
    return times, missing


def summary(rows: list[Json], late: list[Json], checks: list[Json], phone: Json, record: list[Json]) -> Json:
    host_times, missing = recorded(rows, record)
    answered = [row for row in rows if row["by"] == "device" and row["case"] != "race"]
    return {
        "questions": len(rows),
        "by_device": sum(row["by"] == "device" for row in rows),
        "by_terminal": sum(row["by"] == "terminal" for row in rows),
        "wrong": [row for row in rows if row.get("resumed") and not row["right"]],
        "unanswered": [row for row in rows if not row.get("resumed")],
        "not_applied": [row for row in answered if row.get("verdict") != "applied"],
        "late": len(late),
        "late_said": dict(sorted(Counter(one["said"] for one in late).items())),
        "late_accepted": [one for one in late if not one["fine"]],
        "failed_checks": [check for check in checks if not check["fine"]],
        "checks": len(checks),
        "missing_lines": missing,
        "phone": phone,
        "kinds": dict(sorted(Counter(row["kind"] for row in rows).items())),
        "cases": dict(Counter(row["case"] for row in rows)),
        "race": dict(Counter(f"{row['by']} won, phone told {row.get('verdict')}"
                             for row in rows if row["case"] == "race")),
        "times": {**timed(rows), "received_resumed": spread(host_times)},
    }


def is_good(result: Json) -> bool:
    lists = ("wrong", "unanswered", "not_applied", "late_accepted", "failed_checks", "missing_lines")
    phone = result["phone"]
    return not any(result[name] for name in lists) and not (phone["faults"] or phone["refused"] or phone["foreign"])


def _cells(*cells: Any) -> str:
    return "| " + " | ".join(str(cell) for cell in cells) + " |"


def _list(counts: dict[str, int]) -> list[str]:
    return [f"- {text}: {number}" for text, number in sorted(counts.items())] or ["- none"]


def _look(result: Json) -> str:
    look = result["times"].get("look")
    return f"{look['median']:.1f} ms, at most {look['p95']:.1f} ms in 95 of 100 cases" if look else "no time"


def table(result: Json) -> list[str]:
    names = [(name, text) for name, text, _, _ in TIMES]
    names.insert(3, ("received_resumed", "Answer in the host record -> its result is at the model"))
    lines = [_cells("Milliseconds", "n", "median", "p95", "longest"), _cells("---", "---:", "---:", "---:", "---:")]
    for name, text in names:
        found = result["times"].get(name)
        if found:
            lines.append(_cells(text, found["n"], *(round(found[key]) for key in ("median", "p95", "max"))))
    return lines


def schedules(trials: dict[str, Json]) -> list[str]:
    """What the separate test runner found, when its results were given."""
    if not trials:
        return []
    numbers = ("pass", "fault", "wrong", "could_not_run", "questions", "answers")
    total = lambda said: sum(said[name] for name in numbers[:4])
    return [
        "## Made-up schedules", "",
        "`yebisu-bell-trial` was written from the documents alone. It plays Claude Code's hooks, the",
        "devices, Apple and attackers against the same program, and breaks what can break: races,",
        "restarts, lost and repeated pushes, wrong clocks, forged and replayed answers.", "",
        _cells("Run", "Schedules", "right", "faults", "**wrong**", "could not run", "questions", "answers"),
        _cells("---", *["---:"] * 7),
        *(_cells(name, total(said), *(said[number] for number in numbers)) for name, said in trials.items()), "",
    ]


def page(about: Json, result: Json, trials: dict[str, Json] | None = None) -> str:
    """The Markdown page. It holds test numbers only."""
    phone = result["phone"]
    count = lambda name: len(result[name])
    lines = [
        "# yebisu-bell: results of the end-to-end test", "",
        "**These are test numbers, not the score.** Real agents and a real Herdr asked made-up",
        "questions on one Linux machine; Apple and the phone were stand-ins on the same machine.",
        "The way through Apple's network, a real iPhone or watch, and the person are not in them.",
        "The score is the owner's week of normal use ([bell.md](bell.md), \"What proves it\").", "",
        f"Written by `scripts/bell/e2e.py` on {about['date']}. Do not edit it by hand; run it again:", "",
        "```sh", *about["commands"], "```", "",
        _cells("Program", "Version"), _cells("---", "---"),
        *(_cells(name, version) for name, version in about["versions"].items()), "",
        "## Answers", "",
        _cells("What", "Count"), _cells("---", "---:"),
        _cells("Questions asked by Claude Code", result["questions"]),
        _cells("answered on the phone", result["by_device"]),
        _cells("answered at the terminal", result["by_terminal"]),
        _cells("**wrong: the agent got something else than was answered to this question**", f"**{count('wrong')}**"),
        _cells("the agent did not go on", count("unanswered")),
        _cells("phone answers that were not reported as applied (races apart)", count("not_applied")),
        _cells("late answers to a question that was over", result["late"]),
        _cells("late answers that were taken, or refused with a wrong reason", count("late_accepted")),
        _cells(f"other checks that failed, of {result['checks']}", count("failed_checks")),
        _cells("lines missing in the host record", count("missing_lines")),
        _cells("pushes, and those that Apple would have refused", f"{phone['pushes']}, {len(phone['refused'])}"),
        _cells("pushes or cards that the phone could not use", len(phone["faults"])),
        _cells("credentials of this machine that reached the model's stand-in", phone["foreign"]), "",
        "\"Wrong\" is judged by the tool result that the model receives and by the files that the",
        "tool wrote or left alone, not by what yebisu-bell says about itself.", "",
        "## Times", "", *table(result), "",
        "- They run from the last byte of the model's message, from the last look at the screen",
        "  that did not show the dialog yet, and from the first byte of the phone's request on an",
        f"  open connection. A look took {_look(result)}.",
        "- A result is at the model after the tool has run, so the small command is included.",
        "- A negative time means that the push was first. The first question after typing is left",
        "  out there, because Claude Code holds its dialog back for half a second after a key.",
        "- Races and questions that were held back on purpose are left out. So are the results of",
        "  calls that asked at the same time: the model gets them together, after the last answer.", "",
        "## What was asked", "",
        _cells("Kind", "Questions"), _cells("---", "---:"),
        *(_cells(kind, number) for kind, number in result["kinds"].items()), "",
        _cells("Case", "Questions", "What happens"), _cells("---", "---:", "---"),
        *(_cells(case, number, CASES.get(case, "")) for case, number in result["cases"].items()), "",
        "Races, terminal and phone within 40 ms:", "", *_list(result["race"]), "",
        "What the phone was told about late answers:", "", *_list(result["late_said"]), "",
        "`lost` means that yebisu-bell had not heard of the terminal's answer yet, but then saw that",
        "the agent took that one.", "",
        *schedules(trials or {}),
    ]
    return "\n".join(lines).rstrip() + "\n"
