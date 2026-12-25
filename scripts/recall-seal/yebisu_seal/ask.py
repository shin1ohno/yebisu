"""`ask`: one night, a handful of questions, one minute.

A person sees the report and the questions at the terminal, with the clock
running from the first moment. A program gets both on stdin and has the same
minute. Either way only numbers are kept and printed.
"""

import collections
import contextlib
import io
import json
import os
import random
import re
import select
import shlex
import subprocess
import tempfile
import termios
import time
import tty

from . import nights, questions
from .home import clean_environment
from .recorder import SHORTEST, RecorderFailed
from .say import Refusal, say
from .text import shows, squeeze, width

MINUTE = 60.0
SLACK = 2000  # milliseconds a gap in the report may be off
WORDING = {
    "ja": {"ready": "{count} 問に 1 分で答えます。Enter で時計が動き出します。",
           "elsewhere": "報告は iPad で開いてください。{count} 問に 1 分で答えます。Enter で時計が動き出します。",
           "keys": "数字で答える　0 = 報告からは分からない　↑↓ で報告を動かす", "clock": "残り {left} 秒　{number}/{count} 問目",
           "unknown": "報告からは分からない"},
    "en": {"ready": "{count} questions in one minute. Enter starts the clock.",
           "elsewhere": "Open the report on the iPad. {count} questions in one minute. Enter starts the clock.",
           "keys": "answer with a digit   0 = the report does not tell   up/down moves the report",
           "clock": "{left} s left   question {number}/{count}", "unknown": "the report does not tell"},
}


def _rows(text, cols):
    """Text as rows of at most `cols` columns, without control characters."""
    rows = []
    for line in text.replace("\t", "    ").split("\n"):
        row, used = "", 0
        for char in line:
            if not char.isprintable():
                continue
            if used + width(char) > cols:
                rows.append(row)
                row, used = "", 0
            row, used = row + char, used + width(char)
        rows.append(row)
    return rows


class Person:
    """The one place where the report and the questions are shown."""

    def __init__(self, language, elsewhere, minute):
        try:
            self.terminal = os.open("/dev/tty", os.O_RDWR | os.O_NOCTTY)
        except OSError as error:
            raise Refusal("no_terminal") from error
        self.words, self.elsewhere, self.minute = WORDING[language], elsewhere, minute

    def write(self, text):
        data = text.encode()
        while data:
            data = data[os.write(self.terminal, data):]

    def size(self):
        cols, rows = os.get_terminal_size(self.terminal)
        return cols or 80, rows or 24  # a terminal without a size says 0

    def key(self, timeout):
        if not select.select([self.terminal], [], [], max(0, timeout))[0]:
            return None
        return os.read(self.terminal, 16).decode("ascii", "replace")

    def draw(self, report, top, question, number, count, left):
        cols, rows = self.size()
        block = _rows(question["text"], cols)
        for index, option in enumerate(question["options"], 1):
            block += _rows(f"  {index}  {option}", cols)
        block += _rows("  0  " + self.words["unknown"], cols) + ["", *_rows(self.words["keys"], cols)]
        clock = self.words["clock"].format(left=max(0, int(left + 0.999)), number=number, count=count)
        room = max(0, rows - len(block) - 2)
        lines = report[top:top + room]
        lines += [""] * (room - len(lines)) + ["-" * cols] + block
        body = "\r\n".join("\x1b[2K" + line for line in lines[:rows - 1])
        self.write(f"\x1b[H{body}\r\n\x1b[2K\x1b[7m{clock}\x1b[0m\x1b[J")

    def ask(self, report, asked, begin):
        """`(answers, seconds)`; an answer is an option's number or None. The
        night is used up from `begin()` on, which is when anything is shown."""
        before = termios.tcgetattr(self.terminal)
        cols, _ = self.size()
        shown = [] if self.elsewhere else _rows(report, cols)
        try:
            tty.setcbreak(self.terminal)
            self.write("\x1b[?1049h\x1b[2J\x1b[H" + self.words["elsewhere" if self.elsewhere else "ready"].format(
                count=len(asked)))
            while True:
                pressed = self.key(3600)
                if pressed is None or "\x03" in pressed or "q" in pressed:
                    raise Refusal("stopped")
                if "\n" in pressed or "\r" in pressed:
                    break
            begin()
            start, answers, top = time.monotonic(), [], 0
            while len(answers) < len(asked) and (left := start + self.minute - time.monotonic()) > 0:
                question = asked[len(answers)]
                self.draw(shown, top, question, len(answers) + 1, len(asked), left)
                pressed = self.key(min(left, 1.0 - (time.monotonic() - start) % 1.0)) or ""
                if pressed in ("\x1b[A", "\x1bOA"):
                    top = max(0, top - 5)
                elif pressed in ("\x1b[B", "\x1bOB", " "):
                    top = min(max(0, len(shown) - 5), top + 5)
                elif pressed.isdigit() and int(pressed[0]) <= len(question["options"]):
                    if start + self.minute > time.monotonic():
                        answers.append(int(pressed[0]) - 1)
            return answers, min(self.minute, time.monotonic() - start)
        finally:
            termios.tcsetattr(self.terminal, termios.TCSAFLUSH, before)
            self.write("\x1b[?1049l")
            os.close(self.terminal)


def ask_program(command, report, asked, minute):
    """The program reads one JSON object and writes a list of option numbers,
    counted from 1; 0 or anything else is no answer."""
    given = json.dumps({"seconds": minute, "report": report, "questions": [
        {"question": question["text"], "options": question["options"]} for question in asked]}, ensure_ascii=False)
    start = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="seal-") as empty:
        try:
            done = subprocess.run(shlex.split(command), input=given.encode(), stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, cwd=empty, env=clean_environment(), timeout=minute, check=False)
            answers = json.loads(done.stdout)
        except (OSError, subprocess.TimeoutExpired, ValueError):
            answers = []
    answers = [answer - 1 if isinstance(answer, int) and not isinstance(answer, bool) else -1
               for answer in answers] if isinstance(answers, list) else []
    return answers[:len(asked)], min(minute, time.monotonic() - start)


def open_evidence(recorder, report):
    """Opens every line of the report: the number that shows its proof."""
    opened = 0
    for places in report.lines:
        try:
            opened += bool(places) and all(proves(recorder.screen(uid, at, seq), quote) for uid, at, seq, quote in places)
        except RecorderFailed:
            continue
    return opened


def proves(screen, quote):
    """An empty quote says that the screen was blank, which can be checked too.
    One of a few letters is on every screen, so it proves something only when
    the screen has nothing longer."""
    if not quote.strip():
        return not screen.strip()
    if len(squeeze(quote)) < SHORTEST and any(len(squeeze(row)) >= SHORTEST for row in screen.split("\n")):
        return False
    return shows(screen, quote)


def unlike(report, text):
    """Rows of the JSON that the text for the person does not have, and
    outcomes that it counts otherwise."""
    rows = sum(1 for _, _, names in report.rows if names and not any(shows(text, name) for name in names))
    counted = collections.Counter(outcome for _, outcome, _ in report.rows)
    for outcome in {*counted, *report.counts} - {"other"}:
        number = counted[outcome]
        # A single stretch without supervision is told in words, not in digits.
        told = not number or outcome == "unwatched" or re.search(rf"(?<!\d){number}(?!\d)", text)
        rows += report.counts.get(outcome, number) != number or not told
    return rows


def hidden(recorder, report, night, terminals):
    """`(gaps, failures)` of the night that the report says nothing about.

    The recorder declares its gaps, and the core wrote down who ended badly.
    What an agent ran in a terminal of its own may be summed up as not listed.
    """
    first, last = night["from"], night["to"]
    recorded, gaps, failures, folded = recorder.terminals(), 0, 0, 0
    for terminal in recorded:
        for gap in recorder.gaps(terminal):
            if gap.lines == 0 or not gap.covers(first, last, 0):
                continue
            gaps += not any((not uids or terminal.uid in uids) and begin - SLACK <= max(gap.first, first)
                            and min(gap.last, last) <= end + SLACK for begin, end, uids in report.missing)
    failed = {uid for uid, outcome, _ in report.rows if outcome in ("failed", "waits")}
    for row in terminals:
        ended = row.get("finished_ms") or 0
        if not first <= ended <= last or not row.get("exit_code"):
            continue
        one = next((one for one in recorded if one.is_terminal(row["core"], row["address"], row["created_ms"])), None)
        if one and one.uid in failed:
            continue
        if row.get("parent"):
            folded += 1
        else:
            failures += 1
    return gaps, failures + max(0, folded - report.unlisted)


def examine(home, recorder, night, text, options):
    """What the report is worth, apart from the answers it led to."""
    row = {"rows": 0, "opened": 0, "dropped": 0, "malformed": 0, "unlike": 0, "gaps": 0, "failures": 0, "read": False}
    try:
        report = recorder.report(night["from"], night["to"])
        row.update(rows=len(report.lines), dropped=report.dropped, malformed=report.malformed, unlike=unlike(report, text),
                   opened=open_evidence(recorder, report))
        row["gaps"], row["failures"] = hidden(recorder, report, night, questions.known_terminals(home, options.core_state))
        row["read"] = True
    except (RecorderFailed, Refusal):
        pass
    return row


def run(home, recorder, options):
    home.only_one("ask")
    if not options.program and options.seconds > MINUTE and not home.generated():
        raise Refusal("minute")
    now = nights.now_ms()
    period = home.period(recorder.build(), now)
    ready = nights.ready(home, home.periods(), now)
    if not ready:
        raise Refusal("no_nights")
    night = random.SystemRandom().choice(ready)
    # What `make` has to say waits until the answers are there.
    with contextlib.redirect_stdout(io.StringIO()) as said:
        asked = questions.make(home, night, options)
    about = {"night": night["key"], "at": now, "period": period["n"], "by": "program" if options.program else "person",
             "asked": len(asked), "kinds": collections.Counter(question["kind"] for question in asked),
             "before": night["chosen"] < night["from"]}

    def begin():
        # From here on the night counts, also when nobody finishes it.
        home.append("results/started.jsonl", about)

    if period["n"] > 1:
        say("rerun", period=period["n"])
    person = None if options.program else Person(options.language, options.elsewhere, options.seconds)
    report = None
    try:
        report = recorder.report_text(night["from"], night["to"])
    except RecorderFailed:
        begin()  # a morning without a report is a morning without an answer
    if report is None:
        answers, seconds = [], 0.0
    elif person:
        answers, seconds = person.ask(report, asked, begin)
    else:
        begin()
        answers, seconds = ask_program(options.program, report, asked, options.seconds)
    good = collections.Counter(question["kind"] for answer, question in zip(answers, asked) if answer == question["right"])
    # First of all what was answered: nothing that follows may lose it.
    home.append("results/ask.jsonl", {
        **about, "right": sum(good.values()), "good": good, "seconds": round(seconds, 1), "late": len(asked) - len(answers),
        "minute": options.seconds})
    print(said.getvalue(), end="")
    if report is None:
        say("no_report")
    say("asked", right=sum(good.values()), count=len(asked), seconds=round(seconds))
    if len(answers) < len(asked):
        say("asked_late", late=len(asked) - len(answers))
    shown = {"rows": 0, "opened": 0, "read": False} if report is None else examine(home, recorder, night, report, options)
    home.append("results/evidence.jsonl", {"night": night["key"], "at": now, "period": period["n"], **shown})
    if not shown["read"]:
        say("no_evidence")
        return
    say("evidence", opened=shown["opened"], rows=shown["rows"] + shown["dropped"] + shown["malformed"])
    say("report_hides", **{name: shown[name] for name in ("gaps", "failures", "unlike")})
