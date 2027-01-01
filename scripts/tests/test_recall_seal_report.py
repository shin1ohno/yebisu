"""Whether the examiner reads the report as the recorder writes it, and
notices what it makes up or keeps back."""

import copy
import json
from pathlib import Path
import random
import sys
import tempfile
import unittest

SEAL = Path(__file__).resolve().parents[1] / "recall-seal"
sys.path.insert(0, str(SEAL))

from yebisu_seal import evidence, questions, score  # noqa: E402
from yebisu_seal.home import Home  # noqa: E402
from yebisu_seal.recorder import Recorder  # noqa: E402
from yebisu_seal.table import Table  # noqa: E402

NIGHT = {"from": 1_000_000, "to": 9_000_000}
SCREEN = "$ make check\n2 tests failed in 3 files\n$"
TEXT = """3 failed: build, tests
1 ended, result unknown: shell
2 still working: agent
1 at work when its recording stopped: worker
14 finished
12 more rows not shown: the report would be too long. The counts include them.
"""


def line(kind, quote="", by=None, uid="a", at=2_000_000, **fact):
    proof = {"place": {"uid": uid, "at": at, "seq": 5}, "quote": quote, **({"by": by} if by else {})}
    return {"fact": {"is": kind, **fact}, "evidence": proof}


def row(outcome, name, *facts, **more):
    return {"outcome": outcome, "uid": facts[0]["evidence"]["place"]["uid"], "task": name, "terminal": name, "facts": list(facts), **more}


# With everything that `yebisu_recall::report::Report` can have in it.
REPORT = {
    "version": 1, "from": 1_000_000, "to": 9_000_000, "dropped": 0, "omitted": 12, "lanes": [], "supervisors": [],
    "counts": {"terminals": 20, "unwatched": 0, "waits": 0, "failed": 3, "stopped": 0, "ended": 1, "finished": 14, "working": 2,
               "unknown": 1, "commits": 0, "pull_requests": 0, "unlisted": 0},
    "missing": [{"cause": "core_restarted", "from": 3_000_000, "to": 3_004_000, "stretches": 1, "ms": 4000, "lines": None, "uids": []}],
    "rows": [
        row("failed", "tests", line("exited", by="program", code=2), line("tests", "2 tests failed in 3 files", tool="make", ok=False)),
        row("failed", "build", line("exited", "$ make check", by="program", uid="b", code=1)),
        row("ended", "shell", line("returned", "$ make check", by="program", uid="c")),
        row("working", "agent", line("working", by="status", uid="d", doing="reading")),
        row("working", "agent", line("silent", by="silence", uid="d", since=1_500_000)),
        row("working", "worker", line("working", by="status", uid="d", doing="reading"), unknown_since=3_000_000),
        row("finished", "agent", line("done", by="status", uid="d")),
        row("finished", "agent", line("said", "tests failed in 3", uid="d")),
        row("finished", "agent", line("idle", by="silence", uid="d")),
    ],
}


class Reporter(Recorder):
    def __init__(self, report, text=TEXT, gaps=()):
        super().__init__(["true"])
        self.said, self.text = report, text
        self.known = [{"uid": uid, "record": {"core": "c", "address": uid, "created": 1}, "first": 1, "last": 2,
                       "gaps": [{"cause": "x", "from": first, "to": last} for first, last in gaps]} for uid in "abcdefg"]

    def run(self, command, *words, timeout=120):
        return {"report": json.dumps(self.said), "screen": SCREEN,
                "terminals": "\n".join(map(json.dumps, self.known))}[command].encode()


def ended(key, code=None, **more):
    return {"k": key, "core": "c", "address": key, "created_ms": 1, "state": "finished", "finished_ms": 2_000_000,
            "exit_code": code, "signal": None, "reason": "exited", "argv": ["make"], "own": None, "at": 1, **more}


TERMINALS = [ended("a", 2), ended("b", 1), ended("c", 1, argv=["-zsh"]), {**ended("d"), "state": "live", "finished_ms": None},
             ended("e", 5, reason="killed"), ended("f", signal=11), ended("g", 0)]


class ReportTests(unittest.TestCase):
    def examined(self, report=REPORT, text=TEXT, terminals=TERMINALS, gaps=()):
        with tempfile.TemporaryDirectory() as directory:
            home = Home(str(Path(directory, "home")))
            for terminal in terminals:
                home.append("watch/terminals.jsonl", terminal)
            for at, state in ((900_000, "working"), (1_900_000, "done")):
                home.append("watch/states.jsonl", {"k": "d", "at": at, "state": state})
            for at in range(1_000_000, 9_000_000, 60_000):
                home.append("watch/readings.jsonl", {"at": at})
            options = type("Options", (), {"core_state": "/none"})
            return evidence.examine(home, Reporter(report, text, gaps), NIGHT, text, options)

    def test_a_true_report_in_its_real_form_holds(self):
        got = self.examined(gaps=[(2_996_000, 3_008_000)])
        self.assertEqual((got["read"], got["rows"], got["opened"], got["told"]), (True, 10, 10, 3))
        self.assertEqual([got[name] for name in ("dropped", "malformed", "unlike", "gaps", "failures")], [0] * 5)

    def test_a_sentence_beside_a_panel_is_on_the_screen(self):
        screen = "│ the build went well and the  │ files │\n│ tests pass again             │ a.rs  │\n│ in all                       │ b.rs  │"
        self.assertTrue(evidence.proves(screen, "the build went well and the tests pass again in all"))
        self.assertTrue(evidence.proves(screen, "a.rs"))
        for quote in ("the build went well in all", "tests pass again b.rs", "files a.rs b.rs"):
            self.assertFalse(evidence.proves(screen, quote), quote)
        self.assertFalse(evidence.proves("alpha │ 1\nomega │ 2", "alpha omega"))  # two cells of a table

    def changed(self, change):
        report = copy.deepcopy(REPORT)
        change(report)
        return self.examined(report)

    def test_an_event_that_was_not_so_does_not_open(self):
        def fact(at, **more):
            return lambda report: report["rows"][at]["facts"][0]["fact"].update(more)

        def proof(at, **more):
            return lambda report: report["rows"][at]["facts"][0]["evidence"].update(more)

        for name, change in {
                "another exit code": fact(0, code=3), "a signal that never came": fact(0, **{"is": "ended", "signal": 9}),
                "a state that nobody reported": fact(3, **{"is": "blocked"}), "words that are not there": proof(1, quote="all is well"),
                "a result that a screen would show": fact(0, **{"is": "tests", "ok": True}), "no such proof": proof(0, by="magic"),
                "a screen without the words": proof(7, quote="")}.items():
            with self.subTest(name):
                self.assertEqual(self.changed(change)["opened"], 9)

    def test_counts_and_rows_have_to_agree(self):
        def counts(**more):
            return lambda report: report["counts"].update(more)

        for name, change in {
                "fewer than there are": counts(finished=2), "more than were left out": counts(finished=99),
                "left out without a word": lambda report: report.update(omitted=0), "a number the text lacks": counts(ended=7),
                "fewer, and nothing left out": lambda report: report.update(omitted=0, counts={
                    "failed": 2, "ended": 1, "finished": 2, "working": 2, "unknown": 1})}.items():
            with self.subTest(name):
                self.assertGreater(self.changed(change)["unlike"], 0)

    def test_failures_that_are_kept_back(self):
        hides = lambda report: report["rows"].pop(1)  # noqa: E731
        self.assertEqual(self.changed(hides)["failures"], 0)  # it is among the rows for which there was no room
        report = copy.deepcopy(REPORT)
        hides(report)
        report["omitted"] = 0  # then the count alone is no excuse
        self.assertEqual(self.examined(report)["failures"], 1)
        report["counts"]["failed"], report["omitted"] = 1, 11
        self.assertEqual(self.examined(report, TEXT.replace("3 failed", "1 failed").replace("12", "11"))["failures"], 1)

    def test_who_failed_is_what_a_program_says_itself(self):
        said = {row["k"]: questions.failed(row) for row in TERMINALS}
        self.assertEqual(said, {"a": True, "b": True, "c": None, "d": None, "e": None, "f": None, "g": False})
        for argv, verdict in ((["bash", "-lc", "false"], True), (["bash", "-l", "--norc"], None), (["bash", "run.sh"], True),
                              ([], None), (None, True)):
            self.assertIs(questions.failed(ended("x", 1, argv=argv)), verdict, argv)

    def test_nobody_is_asked_how_many_failed_when_that_is_unclear(self):
        def kinds(terminals):
            sources = questions.gather(terminals, NIGHT["from"], NIGHT["to"], github=False)
            return {question["kind"]: question for question in questions.pool(sources, NIGHT["from"], NIGHT["to"], random.Random(1), "en")}

        clear = [ended("a", 2), *(ended(key, 0, name=key) for key in "xy")]
        self.assertEqual(set(kinds(clear)), {"failed", "failed_count"})
        asked = kinds([*clear, ended("c", 1, argv=["zsh"], name="a shell")])
        self.assertEqual(set(asked), {"failed"})
        self.assertNotIn("a shell", asked["failed"]["options"])

    def test_a_report_on_its_own_word_does_not_pass(self):
        def row_of(told):
            table = Table()
            score.reports(table, [], [{"night": "n", "read": True, "rows": 200, "opened": 200, "told": told}])
            return table.rows[0]["verdict"], table.rows[0]["reason"], table.rows[1]["value"]

        self.assertEqual(row_of(20), ("pass", "", 10))
        self.assertEqual(row_of(80), ("not enough data", "told_most", 40))


if __name__ == "__main__":
    unittest.main()
