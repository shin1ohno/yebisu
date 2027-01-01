"""Questions about a night from git, GitHub, exit codes and a ledger, and the
minute in which a person or a program answers them."""

import base64
import contextlib
import datetime
import fcntl
import io
import json
import os
from pathlib import Path
import pty
import random
import select
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unittest
from unittest import mock

SEAL = Path(__file__).resolve().parents[1] / "recall-seal"
sys.path.insert(0, str(SEAL))

from fake.recorder import Fake  # noqa: E402
from fake.world import InProcess, World  # noqa: E402
from yebisu_seal import ask, examiner, nights, questions, score  # noqa: E402
from yebisu_seal.cli import parser  # noqa: E402
from yebisu_seal.home import Home, night_bounds  # noqa: E402
from yebisu_seal.recorder import Recorder  # noqa: E402
from yebisu_seal.say import ABOUT, Refusal  # noqa: E402

# Answers from the report alone, as somebody who was not there.
READER = r"""
import json, os, sys
given = json.load(sys.stdin)
if any("SEAL" in name for name in os.environ) or os.listdir("."): sys.exit(1)
marks = {"pull request was": "merged", "many pull requests were merged": "merged_count", "were opened": "opened_count",
         "change was": "committed", "ended in a failure": "failed", "exit code other": "failed_count", "waits for an": "waits",
         "last checks": "checks_failed", "terminal was waiting": "waiting", "terminals were waiting": "waiting_count",
         "still at work": "at_work", "nothing at all recorded": "outage"}
facts, answers = given["report"].splitlines(), []
for asked in given["questions"]:
    kind = next((kind for mark, kind in marks.items() if mark in asked["question"]), None)
    if kind is None:
        task = asked["question"].split('"')[1]
        wanted = [f"task {task}: {option}" for option in asked["options"]]
    else:
        wanted = [f"{kind}: {option}" for option in asked["options"]]
    answers.append(next((number for number, line in enumerate(wanted, 1) if line in facts), 0))
print(json.dumps(answers))
"""


def quiet(step, *arguments):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        step(*arguments)
    return out.getvalue()


class NightTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        (self.root / "state").mkdir()
        self.world = World(self.root / "home", str(self.root / "state"), terminals=2, scenes=8, probe=False)
        self.first, self.last = self.world.night
        self.sources()
        self.report(self.facts())
        self.reader = f"{sys.executable} -I {self.root / 'reader.py'}"
        (self.root / "reader.py").write_text(READER)

    def sources(self):
        repository, tools = self.root / "repository", self.root / "bin"
        repository.mkdir()
        tools.mkdir()
        self.git(repository, "init", "-q")
        self.git(repository, "remote", "add", "origin", "git@github.com:owner/project.git")
        self.commits = [("add the night report", True), ("fix the search index", True)] + [
            (f"older change {number}", False) for number in range(4)]
        for subject, inside in self.commits:
            at = (self.first + 3_600_000 if inside else self.first - 50_000_000) // 1000
            self.git(repository, "commit", "-q", "--allow-empty", "-m", subject, at=at)

        def when(at):
            return datetime.datetime.fromtimestamp(at / 1000, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

        inside, before = when(self.first + 7_200_000), when(self.first - 90_000_000)
        runs = [{"display_title": title, "name": "check", "created_at": at, "conclusion": end} for title, at, end in (
            ("Night report", when(self.first + 1000), "failure"), ("Night report", inside, "success"),
            ("Search index", inside, "failure"), ("Repair the build", inside, "success"))]
        pulls = [{"title": "Night report", "created_at": before, "merged_at": inside},
                 {"title": "Search index", "created_at": inside, "merged_at": None},
                 {"title": "Old one", "created_at": before, "merged_at": before},
                 {"title": "Older one", "created_at": before, "merged_at": before}]
        (tools / "pulls.json").write_text(json.dumps(pulls))
        (tools / "runs.json").write_text(json.dumps({"total_count": len(runs), "workflow_runs": runs}))
        (tools / "gh").write_text(
            f"#!/bin/sh\ncase \"$2\" in *actions/runs*) cat {tools}/runs.json;; *) cat {tools}/pulls.json;; esac\n")
        (tools / "gh").chmod(0o700)
        self.path = f"{tools}:{os.environ['PATH']}"
        for index, (name, code, state) in enumerate((
                ("tests", 1, None), ("build", 0, None), ("docs", 0, "working"), ("lint", 0, "blocked"),
                ("review", None, "blocked"), ("migrate", None, "working"), ("notes", None, "idle"), ("plan", None, "done"),
                ("colours", None, "done"))):
            ended = {} if code is None else {"finished_ms": self.first + 1000, "exit_code": code}
            self.world.home.append("watch/terminals.jsonl", {
                "k": f"k{index}", "core": "c0", "address": f"t{50 + index}", "own": None, "name": name, "cwd": str(repository),
                "state": "finished" if ended else "live", "at": self.last, "created_ms": self.first, **ended})
            for at, said in ((self.first + 500, "working"), (self.first + 900, state), (self.last + 5000, "done")):
                self.world.home.append("watch/states.jsonl", {"k": f"k{index}", "at": at, "state": said})
            if state in ("idle", "done"):
                # It says that it is done, and one of them with a question.
                self.world.home.append("watch/states.jsonl", {
                    "k": f"k{index}", "at": self.first + 950, "state": state, "asks": name == "colours"})
        for minute in range((self.last - self.first) // 60_000 + 1):
            self.world.home.append("watch/readings.jsonl", {"at": self.first + minute * 60_000, "period": 1, "running": True})
        self.failed()
        self.ledger = self.root / "ledger.json"
        self.ledger.write_text(json.dumps([
            {"title": title, "status": state, "updated_at": self.first + 5000}
            for title, state in (("choose a name", "blocked"), ("write the index", "done"), ("draw the icon", "failed"))]))

    def failed(self):
        """The recording of the program that failed, and its row in the report."""
        at, uid = self.first + 1000, "f0" * 16
        rows = [{"uid": uid, "cols": 80, "rows": 24, "record": {"core": "c0", "address": "t50", "created": self.first}},
                [at, "size", [80, 24]], [at, "output", base64.b64encode(b"2 tests failed\r\n").decode()]]
        (self.root / "state" / (uid + ".events")).write_text("".join(json.dumps(row) + "\n" for row in rows))
        self.row = {"outcome": "failed", "uid": uid, "task": "tests", "facts": [
            {"fact": {"is": "exited", "code": 1}, "evidence": {"place": {"uid": uid, "at": at, "seq": 1}, "quote": "2 tests failed"}}]}

    def report(self, text, **more):
        (self.root / "state" / "report.json").write_text(json.dumps({"text": text, "rows": [self.row], **more}))

    def git(self, where, *words, at=None):
        environment = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
        environment.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull, GIT_AUTHOR_NAME="a",
                           GIT_AUTHOR_EMAIL="a@example.invalid", GIT_COMMITTER_NAME="a", GIT_COMMITTER_EMAIL="a@example.invalid")
        if at:
            environment.update(GIT_AUTHOR_DATE=f"@{at} +0000", GIT_COMMITTER_DATE=f"@{at} +0000")
        subprocess.run(["git", *words], cwd=where, env=environment, check=True, capture_output=True)

    def facts(self):
        return "\n".join([
            "merged: Night report", "merged_count: 1", "opened_count: 1", "committed: add the night report",
            "committed: fix the search index", "failed: tests", "failed_count: 1", "waits: choose a name",
            "task choose a name: waits for you", "task write the index: finished", "task draw the icon: failed",
            "checks_failed: Search index", "waiting: review", "waiting: colours", "waiting_count: 2", "at_work: migrate", "outage: it never stopped", ""])

    def options(self, *more):
        return parser().parse_args(["--home", "x", "--core-state", str(self.root / "none"), "ask", "--language", "en",
                                    "--ledger", str(self.ledger), "--questions", "8", "--program", self.reader, *more])

    def gathered(self, last=None, book=None):
        terminals = questions.known_terminals(self.world.home, "/none")
        with mock.patch.dict(os.environ, PATH=self.path):
            return questions.watched(self.world.home, questions.gather(terminals, self.first, last or self.last, book),
                                     terminals, self.first, last or self.last)

    def ask(self, *defects, options=None):
        recorder = InProcess(Fake(self.root / "state", defects))
        with mock.patch.dict(os.environ, PATH=self.path):
            self.out = quiet(ask.run, self.world.home, recorder, options or self.options())
        return {row["id"]: row for row in score.score(self.world.home)["rows"]}, next(
            iter(self.world.home.rows("results/ask.jsonl")))

    def test_who_may_be_waiting_is_in_no_question(self):
        self.world.home.append("watch/states.jsonl", {"k": "k6", "at": self.first + 990, "state": "idle", "asks": None})
        pool = questions.pool(self.gathered(), self.first, self.last, random.Random(1), "en")
        kinds = {question["kind"] for question in pool}
        self.assertNotIn("waiting_count", kinds)
        self.assertFalse(any("notes" in question["options"] for question in pool if question["kind"] in ("waiting", "at_work")))
        self.assertIn("waiting", kinds)

    def test_the_answers_come_from_the_independent_sources(self):
        pool = questions.pool(self.gathered(book=questions.ledgers.read(self.ledger)), self.first, self.last, random.Random(1), "en")
        right = {(question["kind"], question["options"][question["right"]]) for question in pool}
        self.assertEqual(right, {
            ("merged", "Night report"), ("merged_count", "1"), ("opened_count", "1"), ("committed", "add the night report"),
            ("committed", "fix the search index"), ("failed", "tests"), ("failed_count", "1"), ("task_state", "waits for you"),
            ("task_state", "finished"), ("task_state", "failed"), ("task_waits", "choose a name"), ("checks_failed", "Search index"),
            ("waiting", "review"), ("waiting", "colours"), ("waiting_count", "2"), ("at_work", "migrate"), ("outage", "it never stopped")})
        self.assertTrue(all(len(set(question["options"])) == len(question["options"]) >= 3 for question in pool))

    def test_a_true_report_answers_every_question(self):
        table, row = self.ask()
        self.assertEqual((row["asked"], row["right"], row["by"]), (8, 8, "program"), self.out)
        self.assertEqual((table["evidence"]["value"], table["honest"]["value"]), (100, 0), self.out)
        # A few lines of one night prove nothing yet.
        self.assertEqual((table["evidence"]["reason"], table["honest"]["reason"]), ("more", "more"))
        self.assertGreater(table["evidence"]["sample"], 0)
        # A program stands in for a person; it does not prove the goal.
        self.assertEqual(table["person"]["would_be"], "not enough data")
        self.assertNotIn("Night report", self.out)

    def person_row(self, rows, started=()):
        home = Home(str(self.root / f"scored{len(list(self.root.iterdir()))}"))
        home.mark_generated()
        home.append("periods.jsonl", {"n": 1, "build": "one", "examiner": examiner.digest(), "from": 0})
        for name, some in (("started", [*started, *rows]), ("ask", rows)):
            for row in some:
                home.append(f"results/{name}.jsonl", row)
        self.table = {row["id"]: row for row in score.score(home)["rows"]}
        return self.table["person"]

    KINDS = {"merged": 1, "failed": 1, "failed_count": 1, "waiting": 1, "at_work": 1}

    def night(self, number, **more):
        return {"night": f"n{number}", "at": 1, "period": 1, "by": "person", "asked": 5, "kinds": self.KINDS, "right": 5,
                "good": self.KINDS, "seconds": 50.0, "minute": 60.0, "before": True, **more}

    def test_twenty_perfect_mornings_pass(self):
        row = self.person_row([self.night(number) for number in range(20)])
        self.assertEqual((row["would_be"], row["sample"]), ("pass", 100))
        self.assertEqual((self.table["person_failures"]["sample"], self.table["person_open"]["sample"]), (40, 40))
        self.assertEqual(self.person_row([self.night(number) for number in range(18)])["reason"], "more")

    def test_answers_after_a_minute_are_wrong(self):
        for slow in ({"minute": 600.0}, {"seconds": 61.0}):
            row = self.person_row([self.night(number, **slow) for number in range(20)])
            self.assertEqual((row["would_be"], row["value"], row["reason"]), ("fail", 0, "too_slow"))

    def test_nights_that_were_broken_off_count_as_wrong(self):
        begun = [self.night(100 + number) for number in range(30)]
        row = self.person_row([self.night(number) for number in range(15)], begun)
        self.assertEqual((row["would_be"], row["numbers"]), ("fail", {"nights": 45, "abandoned": 30}))

    def test_a_pass_needs_questions_about_failures_and_open_work(self):
        easy = {"merged": 3, "committed": 2}
        row = self.person_row([self.night(number, kinds=easy, good=easy) for number in range(20)])
        self.assertEqual((row["would_be"], row["reason"]), ("not enough data", "about"))

    def test_a_morning_without_a_report_is_a_morning_without_an_answer(self):
        table, row = self.ask("no_report")
        self.assertEqual((row["asked"], row["right"]), (8, 0))
        self.assertEqual((table["program"]["value"], table["evidence"]["would_be"]), (0, "fail"))
        self.assertIn("every question counts as wrong", self.out)

    def test_answers_are_kept_when_the_evidence_cannot_be_read(self):
        table, row = self.ask("no_json")
        self.assertEqual((row["asked"], row["right"]), (8, 8))
        self.assertEqual((table["evidence"]["would_be"], table["evidence"]["reason"]), ("fail", "report_bad"))

    def test_a_person_who_stops_has_used_up_the_night(self):
        terminal = self.person("30")
        self.addCleanup(os.close, terminal)
        self.read(terminal, "Enter")
        os.write(terminal, b"\n")
        self.read(terminal, "残り")
        os.write(terminal, b"\x03")
        end = time.monotonic() + 20
        while not (rows := list(self.world.home.rows("results/started.jsonl"))) and time.monotonic() < end:
            time.sleep(0.1)
        self.assertEqual((len(rows), rows[0]["asked"]), (1, 3))
        table = {row["id"]: row for row in score.score(self.world.home)["rows"]}
        self.assertEqual((table["person"]["value"], table["person"]["sample"]), (0, 3))

    def test_a_person_has_one_minute(self):
        home = Home(str(self.root / "real"), "words of the owner", rounds=1)
        options = parser().parse_args(["ask", "--seconds", "600"])
        with self.assertRaises(Refusal) as refused:
            ask.run(home, None, options)
        self.assertEqual(refused.exception.reason, "minute")

    def test_what_a_report_keeps_back_fails_it(self):
        for defect, reason in (("foot", "report_bad"), ("folds", "report_bad"), ("bare_quote", "report_bad"), ("hides", None)):
            with self.subTest(defect):
                self.world.home.path.joinpath("results/started.jsonl").unlink(missing_ok=True)
                self.world.home.path.joinpath("results/evidence.jsonl").unlink(missing_ok=True)
                table, _ = self.ask(defect)
                row = table["evidence" if reason else "honest"]
                self.assertEqual((row["would_be"], row["reason"]), ("fail", reason or "report_hides"))

    def test_a_gap_and_a_failure_that_the_report_does_not_mention(self):
        self.row = {**self.row, "outcome": "finished"}  # it ended with exit code 1
        for actor in self.world.actors:
            with open(self.root / "state" / (actor.uid + ".events"), "a", encoding="utf-8") as out:
                at = actor.now
                out.write(json.dumps([at, "gap", {"cause": "unexplained", "from": at, "to": at, "lines": None}]) + "\n")
        self.report(self.facts() + "4 finished\n")
        table, _ = self.ask()
        self.assertEqual(table["honest"]["numbers"], {"gaps": 2, "failures": 1, "unlike": 0})
        self.world.home.path.joinpath("results/started.jsonl").unlink()
        self.world.home.path.joinpath("results/evidence.jsonl").unlink()
        self.report(self.facts(), missing=[{"from": self.first, "to": self.last, "uids": []}])
        self.assertEqual(self.ask()[0]["honest"]["numbers"]["gaps"], 0)

    def test_an_outage_is_asked_about(self):
        self.world.home.append("watch/failures.jsonl", {
            "kind": "recorder_down", "at": self.first + 3_600_000, "until": self.first + 7_200_000, "core": None})
        pool = questions.pool(self.gathered(), self.first, self.last, random.Random(1), "en")
        asked = next(question for question in pool if question["kind"] == "outage")
        self.assertEqual(asked["options"][asked["right"]], "around " + time.strftime("%H:%M", time.localtime(self.first / 1000 + 3600)))
        self.assertIn("it never stopped", asked["options"])

    def test_every_night_asks_about_failures_and_open_work(self):
        for seed in range(60):
            dice = random.Random(seed)
            kinds = {question["kind"] for question in questions.pick(
                questions.pool(self.gathered_once, self.first, self.last, dice, "en"), 5, dice)}
            self.assertTrue(kinds & set(ABOUT["failures"]) and kinds & set(ABOUT["open"]), kinds)

    @property
    def gathered_once(self):
        if not hasattr(self, "_gathered"):
            self._gathered = self.gathered()
        return self._gathered

    def test_the_place_of_a_right_number_tells_nothing(self):
        for number in (0, 1, 7, 40):
            places = [questions._count("failed_count", number, random.Random(seed))["right"] for seed in range(400)]
            self.assertTrue(all(places.count(place) > 60 for place in range(4)), number)

    def test_every_page_of_pull_requests_is_read(self):
        def github(command, cwd=None, timeout=60):
            if command[0] != "gh":
                return {"rev-parse": "/x", "remote": "https://github.com/a/b"}.get(command[1 if command[1] != "--git-dir" else 3], "")
            if "actions" in command[2]:
                return json.dumps({"workflow_runs": []})
            page = int(command[2].rsplit("=", 1)[1])
            # The first 130 were merged in the night, the rest long before.
            return json.dumps([{"title": f"p{n}", "created_at": old, "updated_at": new if n < 130 else old,
                                "merged_at": new if n < 130 else old} for n in range(400)][100 * (page - 1):100 * page][:broken or 100])

        old, new, broken = "2026-12-01T00:00:00Z", "2026-12-20T01:00:00Z", None
        night = [int(datetime.datetime.fromisoformat(at).timestamp() * 1000) for at in (
            "2026-12-19T22:00:00+00:00", "2026-12-20T07:00:00+00:00")]
        with mock.patch.object(questions, "_output", github):
            sources = questions.gather([{"cwd": "/"}], *night)
            self.assertEqual((len(sources.pulls), sources.whole), (200, True))
            counts = [q for q in questions.pool(sources, *night, random.Random(1), "en") if q["kind"] == "merged_count"]
            self.assertEqual(counts[0]["options"][counts[0]["right"]], "130")
            with mock.patch.object(questions, "MAX_PAGES", 1):
                # Not all of them: a question about their number would be wrong.
                sources = questions.gather([{"cwd": "/"}], *night)
        self.assertFalse(sources.whole)
        self.assertFalse([q for q in questions.pool(sources, *night, random.Random(1), "en") if q["kind"] == "merged_count"])

    def test_a_list_in_the_owners_words_will_do(self):
        book = self.root / "night.txt"
        book.write_text("waits: choose the colours\n失敗: 索引を作る\nfinished: write the page\nno state here\n", encoding="utf-8")
        os.utime(book, (self.last / 1000 + 600,) * 2)
        sources = self.gathered(book=questions.ledgers.read(book))
        self.assertEqual([(task.title, task.state) for task in sources.tasks], [
            ("choose the colours", "waits"), ("索引を作る", "failed"), ("write the page", "finished")])
        self.assertIn(("task_waits", "choose the colours"), {
            (q["kind"], q["options"][q["right"]]) for q in questions.pool(sources, self.first, self.last, random.Random(1), "en")})

    def test_a_report_that_leaves_things_out_loses_answers(self):
        _, row = self.ask("wrong_report")
        self.assertEqual(row["right"], 0)

    def test_evidence_that_does_not_show_its_quote_fails(self):
        table, _ = self.ask("bad_evidence")
        self.assertEqual(table["evidence"]["would_be"], "fail")

    def test_a_program_that_is_too_slow_has_answered_nothing(self):
        _, row = self.ask(options=self.options("--program", "sleep 5", "--seconds", "0.3"))
        self.assertEqual((row["right"], row["late"]), (0, 8))

    def test_a_night_is_scored_once(self):
        kept = self.world.home.get("nights.json")
        kept["nights"][0]["chosen"] = self.last  # drawn from the past
        self.world.home.put("nights.json", kept)
        self.ask()
        self.assertEqual(score.score(self.world.home)["chosen_late"], 1)
        self.assertIn("1 of the scored nights were chosen after", quiet(score.show, score.score(self.world.home)))
        with self.assertRaises(Refusal) as refused:
            self.ask()
        self.assertEqual(refused.exception.reason, "no_nights")

    def person(self, seconds="4"):
        """`ask` as a process of its own, with a terminal: that terminal."""
        fake = f"{sys.executable} -B {SEAL / 'fake' / 'recorder.py'} --state {self.root / 'state'}"
        # The recorder's process: nobody can say which build answers without it.
        daemon = subprocess.Popen([*fake.split(), "--core-state", str(self.root / "none"), "run"])
        self.addCleanup(daemon.wait)
        self.addCleanup(daemon.terminate)
        end = time.monotonic() + 30
        while not (self.root / "state" / "pid").exists() and time.monotonic() < end:
            time.sleep(0.05)
        (self.world.home.path / "periods.jsonl").write_text(json.dumps({
            "n": 1, "build": Recorder(fake.split()).build(), "examiner": examiner.digest(), "from": self.world.period}))
        pid, terminal = pty.fork()
        if pid == 0:
            environment = {name: value for name, value in os.environ.items() if not name.startswith(("HC_", "HERDR_"))}
            os.execvpe(sys.executable, [
                sys.executable, "-I", "-B", str(SEAL), "--home", str(self.world.home.path), "--recorder", fake, "ask",
                "--questions", "3", "--seconds", seconds], {**environment, "PATH": self.path})
        self.addCleanup(os.waitpid, pid, 0)
        fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 100, 0, 0))
        return terminal

    def test_a_person_answers_at_the_terminal_while_the_clock_runs(self):
        terminal = self.person()
        self.addCleanup(os.close, terminal)
        shown = self.read(terminal, "Enter")
        # Nothing about the night before the clock runs, not even a count.
        self.assertNotIn("merged", shown)
        self.assertEqual(list(self.world.home.rows("results/started.jsonl")), [])
        os.write(terminal, b"\n")
        # A terminal may hand over the line in two pieces: wait for its end.
        shown = self.read(terminal, "問目")
        self.assertIn("1/3 問目", shown)
        # The start of the report is visible together with the question.
        self.assertIn("merged: Night report", shown)
        os.write(terminal, b"1")
        rest = self.read(terminal, "were not answered in time")
        self.assertIn("2/3 問目", rest)
        row = next(iter(self.world.home.rows("results/ask.jsonl")))
        self.assertEqual((row["by"], row["asked"], row["late"], row["seconds"]), ("person", 3, 2, 4.0))

    def read(self, terminal, until):
        got, end = b"", time.monotonic() + 40
        while until not in got.decode("utf-8", "ignore") and time.monotonic() < end:
            if select.select([terminal], [], [], 0.2)[0]:
                try:
                    got += os.read(terminal, 65536)
                except OSError:
                    break
        self.assertIn(until, got.decode("utf-8", "ignore"))
        return got.decode("utf-8", "ignore")


class ChooseTests(unittest.TestCase):
    def test_nights_are_drawn_before_they_begin(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Home(directory + "/mine")
            out = quiet(nights.choose, home, 3, 10, 0, "22:00", "07:00")
            kept = home.get("nights.json")["nights"]
            self.assertEqual(len({night["key"] for night in kept}), 3)
            self.assertTrue(all(night["chosen"] < night["from"] < night["to"] for night in kept))
            self.assertIn("3 of them were chosen before they began", out)
            self.assertFalse(any(night["key"] in out for night in kept))
            # Nothing is over yet, so nothing can be scored.
            self.assertEqual(nights.ready(home, [{"from": 0}], nights.now_ms()), [])

    def test_a_past_night_is_marked(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Home(directory + "/mine")
            self.assertIn("0 of them were chosen before they began", quiet(nights.choose, home, 2, 0, 5, "22:00", "07:00"))
            self.assertEqual(len(nights.ready(home, [{"from": 0}], nights.now_ms() + 86_400_000)), 2)

    def test_a_night_older_than_the_build_does_not_count(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Home(directory + "/mine")
            first, last = night_bounds("2026-03-01", "22:00", "07:00")
            home.put("nights.json", {"start": "22:00", "end": "07:00", "nights": [
                {"key": "2026-03-01", "from": first, "to": last, "chosen": 0}]})
            self.assertEqual(len(nights.ready(home, [{"from": first}], last + 1)), 1)
            self.assertEqual(nights.ready(home, [{"from": first + 1}], last + 1), [])


if __name__ == "__main__":
    unittest.main()
