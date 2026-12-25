"""What must have happened, read from the hooks' output and the host record only.

Every function returns the problems it found as sentences; none is good news.
"""

from __future__ import annotations

from typing import Any

Json = dict[str, Any]
NO_CLOSED = {"result": "closed", "detail": "answered_at_terminal"}


def of(lines: list[Json], event: str, question: str) -> list[Json]:
    return [line for line in lines if line["event"] == event and line.get("question") == question]


def fits(got: Any, wanted: Any) -> bool:
    """Whether ``got`` holds everything of ``wanted``; it may hold more."""
    if isinstance(wanted, dict):
        return isinstance(got, dict) and all(name in got and fits(got[name], value) for name, value in wanted.items())
    return got == wanted


def answered(lines: list[Json], question: str, device: str, got: Json | None, wanted: Json) -> list[str]:
    """One press of this device reached the agent, once, and unchanged."""
    problems = []
    if not fits(got, wanted):
        problems.append(f"WRONG: the hook printed {got}, not {wanted}")
    steps = [(line["event"], line.get("result") or (line.get("outcome") or {}).get("result"))
             for line in lines if line.get("question") == question
             and line["event"] in ("answer_received", "committed", "handed_over", "answer_decided")]
    if steps != [("answer_received", None), ("committed", None), ("handed_over", "applied"), ("answer_decided", "applied")]:
        problems.append(f"the record tells another story of the answer: {steps}")
    if any(line["device"] != device for event in ("answer_received", "committed") for line in of(lines, event, question)):
        problems.append("WRONG: another device answered")
    ends = [(line["by"], line["reason"]) for line in of(lines, "resolved", question)]
    if ends != [("device", "answered")]:
        problems.append(f"the question ended as {ends}, not once by the device")
    if not of(lines, "resumed", question):
        problems.append("the agent was not seen going on")
    return problems


def left_alone(lines: list[Json], question: str, got: Json | None, *, presses: int | None = None) -> list[str]:
    """Somebody at the terminal was first: whatever was pressed, nothing of it
    counted. ``presses``: how many must have arrived, when that is known."""
    problems = []
    received = of(lines, "answer_received", question)
    if presses is not None and len(received) != presses:
        problems.append(f"{len(received)} presses arrived, not {presses}")
    ends = [line["outcome"] for line in of(lines, "answer_decided", question)]
    if any(outcome["result"] != "lost" and outcome != NO_CLOSED for outcome in ends):
        problems.append(f"WRONG: an outdated press ended as {ends}")
    if len(ends) != len(received):
        problems.append(f"{len(received)} presses, but {len(ends)} results")
    # The hook may have spoken only when the program could not know yet.
    if got is not None and not any(outcome["result"] == "lost" for outcome in ends):
        problems.append(f"WRONG: the hook printed {got} for a question that was answered at the terminal")
    reasons = [line["reason"] for line in of(lines, "resolved", question)]
    if reasons != ["answered_at_terminal"]:
        problems.append(f"the question ended as {reasons}, not once at the terminal")
    return problems


def whole(lines: list[Json], questions: list[str], device: str) -> list[str]:
    """The record as a whole: nothing missing, nothing invented."""
    problems = []
    if [line["seq"] for line in lines] != list(range(1, len(lines) + 1)):
        problems.append("the record has a hole")
    if [line["question"] for line in lines if line["event"] == "wait"] != questions:
        problems.append("the record has other questions than the agents asked")
    known = set(questions)
    for line in lines:
        if line.get("question") is not None and line["question"] not in known:
            problems.append(f"WRONG: a line {line['event']} about a question nobody asked")
        if line["event"] == "gap":
            problems.append("the program may have missed something")
        if line["event"] == "refused_unsigned":
            problems.append(f"{line['count']} answers were not signed as they should be")
    if [line["device"] for line in lines if line["event"] == "device_paired"] != [device]:
        problems.append("not exactly this one device was paired")
    for question in questions:
        if len(of(lines, "committed", question)) > 1:
            problems.append("WRONG: a question was answered twice")
        if len(of(lines, "resolved", question)) != 1:
            problems.append("a question did not end exactly once")
    return problems


def reported(report: Json, questions: int) -> list[str]:
    """`yebisu-bell report --json` about the finished run. It leaves the questions
    of a run with a [trial] section out of its numbers, but audits every answer."""
    problems = [f"the report found: {fault}" for fault in report["faults"]]
    audit = report["audit"]
    if audit["wrong"] or audit["unproven"] or audit["found"] or not audit["complete"]:
        problems.append(f"WRONG: the report's audit says {audit}")
    if report["excluded"]["trial"] != questions:
        problems.append(f"the report knows {report['excluded']['trial']} questions, not {questions}")
    for record in report["records"]:
        if not record["whole"] or record["gaps"] or record["crashes"]:
            problems.append("the report calls the record incomplete")
    return problems


def notice(lines: list[Json], push: str) -> Json:
    """What the record knows of one push that `simctl push` delivered. A receipt
    of the surface `extension` can only come from the notification extension."""
    receipts = [line for line in lines if line["event"] == "receipt" and line["push"] == push]
    return {"extension_ran": any(line["surface"] == "extension" for line in receipts),
            "receipts": [{name: line[name] for name in ("seen", "surface", "opened")} for line in receipts]}
