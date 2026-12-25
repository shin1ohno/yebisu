"""The commands. Everything that goes wrong ends in one line that names
neither a path nor any content."""

import argparse
import getpass
import json
import os
import shlex
import sys
import traceback

from . import ask, compare, examiner, load, nights, phrases, questions, score, watch
from .home import VARIABLE, Home
from .recorder import Recorder, RecorderFailed
from .say import BY_HAND, LINES, Refusal, refuse, say

WORDS = 12  # characters that the words for the directory have at least

STATE = os.path.join(
    os.environ.get("XDG_STATE_HOME") or os.path.join(os.path.expanduser("~"), ".local", "state"), "yebisu-recorder")


def parser():
    top = argparse.ArgumentParser(prog="yebisu-seal", description="Examines the night recorder and returns scores only.")
    top.add_argument("--home", help="the examiner's own directory. Every program of yours can see it here, so without this "
                                    "option it is asked for, like the words that open it; or both are read from standard input")
    top.add_argument("--recorder", default="yebisu-recorder", help="the recorder's command")
    top.add_argument("--core-state", help="herdr-core's state directory, when it is not the usual one")
    commands = top.add_subparsers(dest="command", required=True)

    def command(name, text):
        return commands.add_parser(name, help=text, description=text)

    def drawing(to):
        to.add_argument("--ahead", type=int, default=14, help="draw from the next AHEAD nights")
        to.add_argument("--count", type=int, default=7, help="how many nights to set aside")
        to.add_argument("--from", dest="start", default="22:00", help="when a night starts")
        to.add_argument("--to", dest="end", default="07:00", help="when a night ends")

    def asking(to):
        to.add_argument("--ledger", help="the task ledger: a JSON file or a directory of them; or your own list, a text file "
                                         "with lines like `waits: choose the colours`")
        to.add_argument("--ledger-fields", help="title=...,state=...,time=... when they are not detected")
        to.add_argument("--no-github", dest="github", action="store_false", help="do not ask GitHub")
        to.add_argument("--questions", type=int, default=5, choices=range(1, 9), help="questions in one night")
        to.add_argument("--language", choices=("ja", "en"), default="ja")

    def searching(to):
        to.add_argument("--limit", type=int, default=6000, help="phrases at most")
        to.add_argument("--jobs", type=int, default=2, help="searches at the same time")
        to.add_argument("--unfinished", action="store_true", help="also use the day that is not over")

    def comparing(to):
        to.add_argument("--settle", type=int, default=900, help="seconds the recorder has to store something")
        to.add_argument("--screens", type=int, default=2000, help="screens at most")
        to.add_argument("--left-out", action="append", default=[], metavar="PATTERN", help="a name, directory, label or session "
                        "that you told the recorder to leave out or to pause; may be given more than once")

    def measuring(to):
        to.add_argument("--pairs", type=int, default=20, help="pairs of the program that works like an agent")
        to.add_argument("--flat-pairs", type=int, default=6, help="pairs of the program that prints flat out")
        to.add_argument("--steps", type=int, default=1500, help="how long the first program works")
        to.add_argument("--rest", type=float, default=1.0, help="seconds of rest before each run")
        to.add_argument("--off", help="stops the whole recorder; without it one terminal is paused")
        to.add_argument("--on", help="starts it again")
        to.add_argument("--session", help="the core session to measure in")

    one = command("watch", "collect the truth beside the recorder, for days")
    one.add_argument("--hours", type=float, default=24 * 15, help="stop after this time")
    one.add_argument("--share", type=float, default=0.25, help="the share of terminals to capture")
    one.add_argument("--captures", type=int, default=8, help="captures at the same time, for each core")
    one.add_argument("--every", type=float, default=20.0, help="seconds between two looks at a screen, on average")
    one.add_argument("--beat", type=float, default=60.0, help="seconds between two readings of the host")
    one.add_argument("--plant-every", type=float, default=300.0, help="seconds between two made-up secrets")
    one.add_argument("--short-every", type=float, default=900.0, help="seconds between two programs that are over at once")
    one.add_argument("--max-mb", type=int, default=8000, help="space for captures")
    one.add_argument("--full-mb", type=int, default=64, help="free space below this counts as a full disk")
    one.add_argument("--recorder-state", default=STATE, help="where the recorder stores")
    one.add_argument("--no-probe", dest="probe", action="store_false", help="start no program of our own")
    one.add_argument("--generated", action="store_true", help="this is a test: nothing here may enter a score")
    drawing(one)
    one = command("choose", "set real nights aside at random")
    drawing(one)
    one.add_argument("--past", type=int, default=0, help="draw from the last PAST nights instead")
    asking(command("questions", "make the questions of the nights that are over"))
    one = command("ask", "one night, a handful of questions, one minute")
    asking(one)
    one.add_argument("--program", help="a program that answers instead of a person")
    one.add_argument("--elsewhere", action="store_true", help="the person reads the report on the iPad")
    one.add_argument("--seconds", type=float, default=ask.MINUTE, help=argparse.SUPPRESS)
    searching(command("phrases", "search what stood on the screens"))
    comparing(command("compare", "hold the recording against the examiner's own"))
    measuring(command("load", "measure programs with the recorder and without"))
    one = command("failure", "note a failure that `watch` cannot see by itself")
    one.add_argument("kind", choices=BY_HAND)
    command("review", "say which masked phrases are secrets, where the examiner cannot tell").set_defaults(answer=None)
    command("version", "print the number of this examiner's own program")
    one = command("score", "the table of all results")
    one.add_argument("--json", action="store_true")
    one.add_argument("--measure", action="store_true", help="first run phrases, compare and load on what is new")
    searching(one)
    comparing(one)
    measuring(one)
    return top


def measure(home, recorder, options):
    period = home.period(recorder.build(), nights.now_ms())["n"]
    steps = [(phrases.run, "no_phrases"), (compare.run, "nothing_to_compare")]
    measured = {row.get("how") for row in home.rows("results/load.jsonl") if row["period"] == period}
    if not measured or (options.off and "stopped" not in measured):
        steps.append((load.run, "no_core"))
    for step, nothing in steps:
        try:
            step(home, recorder, options)
        except Refusal as refusal:
            if refusal.reason != nothing:
                raise


def make_questions(home, recorder, options):
    ready = nights.ready(home, home.periods(), nights.now_ms())
    if not ready:
        raise Refusal("no_nights")
    for night in ready:
        questions.make(home, night, options)


def note(home, options):
    at = nights.now_ms()
    home.append("watch/failures.jsonl", {"kind": options.kind, "at": at, "until": at, "noted": True})
    say("noted", kind=options.kind)


def _ask(what, seen):
    """From the person at the terminal, or the next line of standard input."""
    if not sys.stdin.isatty():
        return sys.stdin.readline().rstrip("\n")
    if seen:
        with open("/dev/tty", "w", encoding="utf-8") as terminal:
            terminal.write(what)
        return sys.stdin.readline().rstrip("\n")
    return getpass.getpass(what)


def open_home(options):
    """The directory, and the words that open it. Both are only typed: an
    argument and the environment of a process can be read by every program of
    the same account."""
    if os.environ.get(VARIABLE):
        raise Refusal("environment")
    path = options.home or _ask("The examiner's directory: ", True)
    if not path:
        raise Refusal("no_home")
    path = os.path.abspath(os.path.expanduser(path))
    if getattr(options, "generated", False) or _is_generated(path):
        return Home(path)
    if examiner.in_a_checkout():
        raise Refusal("checkout")
    words = _ask("The words that open it: ", False)
    if len(words) < WORDS:
        raise Refusal("short_words")
    if sys.stdin.isatty() and not os.path.exists(os.path.join(path, "key.json")) and _ask("Once more: ", False) != words:
        raise Refusal("wrong_words")
    return Home(path, words)


def _is_generated(path):
    """Test data is not sealed; the mark says so, and nothing in it is judged."""
    try:
        with open(os.path.join(path, "generated.json"), "rb") as mark:
            return json.loads(mark.read(16)) is True and not os.path.exists(os.path.join(path, "key.json"))
    except (OSError, ValueError):
        return False


def run(options):
    if options.command == "version":
        say("examiner", digest=examiner.short())
        return 0
    if os.environ.get("HC_TERMINAL_ID") or os.environ.get("HERDR_PANE_ID"):
        raise Refusal("recorded_terminal")
    if bool(getattr(options, "off", None)) != bool(getattr(options, "on", None)):
        raise Refusal("both")
    home = open_home(options)
    if options.command == "score" and not options.measure:
        return score.run(home, options, nights.now_ms())
    if options.command == "failure":
        return note(home, options)
    if options.command == "review":
        return phrases.review(home, None, options)
    if options.command == "choose" or (options.command == "watch" and not home.get("nights.json")):
        past = getattr(options, "past", 0)
        nights.choose(home, options.count, options.ahead, past, options.start, options.end)
        if options.command == "choose":
            return 0
    recorder = Recorder(shlex.split(options.recorder))
    step = {"watch": watch.watch, "questions": make_questions, "ask": ask.run, "phrases": phrases.run,
            "compare": compare.run, "load": load.run, "score": measure}[options.command]
    step(home, recorder, options)
    return score.run(home, options, nights.now_ms()) if options.command == "score" else 0


def main(arguments=None):
    options = parser().parse_args(arguments)
    try:
        return run(options) or 0
    except Refusal as refusal:
        refuse(refusal)
        return 2
    except RecorderFailed:
        refuse(Refusal("recorder_failed"))
        return 2
    except KeyboardInterrupt:
        refuse(Refusal("stopped"))
        return 130
    except Exception as error:  # the message could quote content, so only its kind and place are shown
        frame = traceback.extract_tb(error.__traceback__)[-1]
        module = os.path.basename(frame.filename)
        print("yebisu-seal: " + LINES["error"].format(error=type(error).__name__, module=module, line=frame.lineno),
              file=sys.stderr)
        return 70
