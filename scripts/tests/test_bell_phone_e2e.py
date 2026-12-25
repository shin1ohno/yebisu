"""The parts of scripts/bell/phone_e2e.py that need no Mac.

With YEBISU_E2E_BELL=/path/to/yebisu-bell also the whole host half against the
real program: once with a pretended app that behaves, and with some that do not,
which the oracle has to notice.
"""
import base64
import contextlib
import copy
import io
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import threading
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts" / "bell"))

import phone_e2e  # noqa: E402
from phone_lab import agent, cases, desk, host, oracle, pretend  # noqa: E402

PROGRAM = os.environ.get("YEBISU_E2E_BELL")
DEVICE, QUESTION = "d" * 32, "a" * 32
ALLOWED = {"behavior": "allow"}
APPLIED = {"result": "applied"}
SWIFT = (ROOT / "phone/UITests/HostTests.swift").read_text(encoding="utf-8")


def story(*events, question=QUESTION):
    """Record lines about one question; an event is a name or a name with fields."""
    lines = []
    for event in events:
        name, more = event if isinstance(event, tuple) else (event, {})
        lines.append({"seq": len(lines) + 1, "event": name, "question": question, **more})
    return lines


def good():
    return story("wait", ("answer_received", {"device": DEVICE}), ("committed", {"device": DEVICE}),
                 ("handed_over", {"result": "applied"}), ("answer_decided", {"device": DEVICE, "outcome": APPLIED}),
                 ("resolved", {"by": "device", "reason": "answered"}), "resumed")


def late(outcome):
    return story("wait", ("resolved", {"by": "terminal", "reason": "answered_at_terminal"}),
                 ("answer_received", {"device": DEVICE}), ("answer_decided", {"device": DEVICE, "outcome": outcome}))


class AnsweredTests(unittest.TestCase):
    def problems(self, lines, got=ALLOWED, wanted=ALLOWED):
        return oracle.answered(lines, QUESTION, DEVICE, got, wanted)

    def test_a_good_answer_has_no_problem(self):
        self.assertEqual(self.problems(good()), [])
        # A hook may say more than what the case asks for.
        self.assertEqual(self.problems(good(), {**ALLOWED, "message": "x"}), [])

    def test_every_missing_or_repeated_line_is_noticed(self):
        for at, line in enumerate(good()):
            if line["event"] in ("wait", "resumed"):
                continue
            without, twice = good(), good()
            del without[at]
            twice.insert(at, copy.deepcopy(line))
            with self.subTest(line=line["event"]):
                self.assertTrue(self.problems(without))
                self.assertTrue(self.problems(twice))
        self.assertTrue(self.problems(good()[:-1]), "an agent that never went on")

    def test_a_wrong_answer_is_called_wrong(self):
        for got in (None, {"behavior": "deny"}, {}):
            self.assertIn("WRONG", self.problems(good(), got)[0])
        options = {"updatedInput": {"answers": {"どれ?": "SQLite"}}}
        other = {"updatedInput": {"answers": {"どれ?": "PostgreSQL"}}}
        more = {"updatedInput": {"answers": {"どれ?": "SQLite", "いつ?": "今"}}}
        self.assertTrue(self.problems(good(), other, options))
        self.assertEqual(self.problems(good(), more, options), [])

    def test_another_device_or_result_is_noticed(self):
        lines = good()
        lines[1]["device"] = "e" * 32
        self.assertTrue(self.problems(lines))
        lines = good()
        lines[4]["outcome"] = {"result": "unknown"}
        self.assertTrue(self.problems(lines))


class LeftAloneTests(unittest.TestCase):
    CLOSED = {"result": "closed", "detail": "answered_at_terminal"}

    def test_a_refused_and_a_lost_press_are_fine(self):
        self.assertEqual(oracle.left_alone(late(self.CLOSED), QUESTION, None, presses=1), [])
        self.assertEqual(oracle.left_alone(late({"result": "lost"}), QUESTION, ALLOWED, presses=1), [])
        self.assertEqual(oracle.left_alone(late(self.CLOSED)[:2], QUESTION, None, presses=0), [])

    def test_a_press_that_counted_is_wrong(self):
        for outcome in (APPLIED, {"result": "unknown"}, {"result": "closed", "detail": "answered"}):
            with self.subTest(outcome=outcome):
                self.assertIn("WRONG", oracle.left_alone(late(outcome), QUESTION, None)[0])

    def test_a_hook_that_spoke_although_the_press_was_refused_is_wrong(self):
        self.assertIn("WRONG", oracle.left_alone(late(self.CLOSED), QUESTION, ALLOWED)[0])

    def test_the_number_of_presses_and_the_end_are_checked(self):
        self.assertTrue(oracle.left_alone(late(self.CLOSED), QUESTION, None, presses=0))
        self.assertTrue(oracle.left_alone(late(self.CLOSED)[:3], QUESTION, None), "a press without a result")
        self.assertTrue(oracle.left_alone(good(), QUESTION, None))


class WholeRecordTests(unittest.TestCase):
    def lines(self):
        lines = [{"event": "start"}, {"event": "device_paired", "device": DEVICE}, *good()]
        return [{**line, "seq": at} for at, line in enumerate(lines, 1)]

    def test_a_whole_record(self):
        self.assertEqual(oracle.whole(self.lines(), [QUESTION], DEVICE), [])

    def test_holes_strangers_and_doubles(self):
        def changed(change):
            lines = self.lines()
            change(lines)
            return oracle.whole(lines, [QUESTION], DEVICE)

        self.assertTrue(changed(lambda lines: lines.pop(4)))
        self.assertTrue(changed(lambda lines: lines[4].update(question="b" * 32)))
        self.assertTrue(changed(lambda lines: lines[7].update(event="committed")))
        self.assertTrue(changed(lambda lines: lines[0].update(event="gap", source="claude_hook")))
        self.assertTrue(changed(lambda lines: lines[0].update(event="refused_unsigned", count=1)))
        self.assertTrue(changed(lambda lines: lines[1].update(device="e" * 32)))
        self.assertTrue(oracle.whole(self.lines(), [], DEVICE), "a question that no agent asked")
        self.assertTrue(oracle.whole(self.lines(), [QUESTION, "b" * 32], DEVICE), "a question without a line")

    def test_the_report_is_read_strictly(self):
        fine = {"faults": [], "excluded": {"trial": 2, "test": 0},
                "audit": {"checked": 2, "wrong": 0, "unproven": 0, "found": [], "complete": True},
                "records": [{"whole": True, "gaps": 0, "crashes": 0}]}
        self.assertEqual(oracle.reported(fine, 2), [])
        self.assertTrue(oracle.reported(fine, 3))
        for path, value in ((("faults",), [{"what": "x"}]), (("audit", "wrong"), 1), (("audit", "unproven"), 1),
                            (("audit", "complete"), False), (("records", 0, "whole"), False),
                            (("records", 0, "gaps"), 1), (("records", 0, "crashes"), 1)):
            report = copy.deepcopy(fine)
            place = report
            for step in path[:-1]:
                place = place[step]
            place[path[-1]] = value
            with self.subTest(path=path):
                self.assertTrue(oracle.reported(report, 2))

    def test_only_a_receipt_of_the_extension_proves_that_it_ran(self):
        line = {"event": "receipt", "push": "p", "seen": "received", "surface": "extension", "opened": True}
        self.assertTrue(oracle.notice([line], "p")["extension_ran"])
        self.assertFalse(oracle.notice([line], "q")["extension_ran"])
        self.assertFalse(oracle.notice([{**line, "surface": "app", "seen": "shown"}], "p")["extension_ran"])


class SmallPartsTests(unittest.TestCase):
    def test_what_a_hook_says(self):
        def printed(decision, event="PermissionRequest"):
            return json.dumps({"hookSpecificOutput": {"hookEventName": event, "decision": decision}}) + "\n"

        self.assertIsNone(agent.heard("\n"))
        self.assertEqual(agent.heard(printed(ALLOWED)), ALLOWED)
        for text in (printed(ALLOWED) * 2, printed({"behavior": "ask"}), printed(ALLOWED, "PreToolUse"), "allow"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                agent.heard(text)

    def test_the_digits_are_read_one_by_one(self):
        self.assertEqual(host.digits_of("確認番号 0 5 6 2 7 4"), "056274")
        for label in ("", "確認番号 5 6 2 7 4", "確認番号 ０ 5 6 2 7 4"):
            with self.subTest(label=label), self.assertRaises(host.Failed):
                host.digits_of(label)

    def test_a_push_token_survives_as_a_launch_argument(self):
        for _ in range(20):
            token = host.push_token()
            self.assertRegex(token, r"\A[A-Za-z0-9]{44}\Z")
            self.assertEqual(len(base64.b64decode(token, validate=True)), 33)

    def test_the_command_line(self):
        options = phone_e2e.arguments(["--bell", "b", "--work", "w"])
        self.assertEqual(options.cases, [*cases.CASES, "notices"])
        self.assertEqual(phone_e2e.arguments(["--bell", "b", "--work", "w", "--cases", "deny,allow"]).cases, ["deny", "allow"])
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            phone_e2e.arguments(["--bell", "b", "--work", "w", "--cases", "nothing"])

    def test_only_the_host_test_runs_and_it_learns_the_folder(self):
        command = phone_e2e.test_command("UDID", Path("/w"), Path("/w/host.xcresult"))
        self.assertIn("-only-testing:YebisuPhoneUITests/HostTests", command)
        self.assertIn("id=UDID", command)
        # Without a signature the app has no Keychain and cannot be paired.
        self.assertIn("CODE_SIGNING_ALLOWED=YES", command)
        self.assertNotIn("CODE_SIGNING_ALLOWED=NO", command)
        given = phone_e2e.test_environment({"PATH": "/bin"}, Path("/tmp/desk"))
        self.assertEqual(given, {"PATH": "/bin", "TEST_RUNNER_YEBISU_DESK": "/tmp/desk"})
        self.assertIn('environment["YEBISU_DESK"]', SWIFT)


class DeskTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.desk = desk.Desk(self.folder / "desk", patience=5)

    def test_orders_and_what_was_seen_belong_together(self):
        def app():
            desk.put(self.desk.folder / "seen-0.json", {})
            for number in (1, 2):
                order = desk.take(self.desk.folder / f"order-{number}.json", 5, lambda: True)
                desk.put(self.desk.folder / f"seen-{number}.json", {"status": order["mark"] + "?"})

        side = threading.Thread(target=app)
        side.start()
        self.desk.begin(5)
        self.assertEqual(self.desk.ask("open", mark="甲"), {"status": "甲?"})
        self.assertEqual(self.desk.ask("open", mark="乙"), {"status": "乙?"})
        side.join()

    def test_a_test_that_ended_is_not_waited_for(self):
        self.desk.is_alive = lambda: False
        with self.assertRaisesRegex(desk.Stuck, "ended"):
            self.desk.ask("open", mark="甲")
        self.desk.is_alive = lambda: True
        self.desk.patience = 0.1
        with self.assertRaisesRegex(desk.Stuck, "within"):
            self.desk.ask("open", mark="甲")


class BothSidesTests(unittest.TestCase):
    """The UI test cannot be run here, so at least the two sides are compared."""

    def test_the_app_the_pretended_app_and_the_script_know_the_same_orders(self):
        swift = set(re.findall(r'^        case "(\w+)"', SWIFT, re.M))
        python = {name[3:] for name in dir(pretend.PretendedApp) if name.startswith("do_")}
        source = (ROOT / "scripts/bell/phone_lab/cases.py").read_text(encoding="utf-8")
        given = set(re.findall(r'desk\.(?:ask|give)\("(\w+)"', source))
        self.assertEqual(swift, python)
        self.assertEqual(swift, given)

    def test_the_fields_of_an_order_and_of_what_was_seen(self):
        def fields(name):
            body = re.search(rf"struct {name}: \w+ \{{\n(.*?)\n    \}}", SWIFT, re.S).group(1)
            return set(re.findall(r"(?:var|let) `?(\w+)`?:", body))

        self.assertEqual(fields("Order"), {"do", "link", "token", "mark", "tap", "words"})
        self.assertEqual(fields("Seen"), {"digits", "status", "buttons", "hints", "texts"})

    def test_the_words_of_the_app_are_still_these(self):
        report = (ROOT / "phone/BellKit/Sources/BellKit/Answer/AnswerReport.swift").read_text(encoding="utf-8")
        texts = (ROOT / "phone/App/Strings.swift").read_text(encoding="utf-8")
        for words in (cases.TAKEN, cases.UNUSED):
            self.assertIn(f'"{words}"', report)
        # What stands there while an answer is on its way, and the hint about presence.
        self.assertIn("送っています", re.search(r'sending = "(.*)"', texts).group(1))
        self.assertIn("本人確認", re.search(r'presenceNext = "(.*)"', texts).group(1))
        self.assertIn('"待っているエージェントはありません。"', texts)


class Swapped(pretend.PretendedApp):
    """Allows when the owner refuses."""

    def _send(self, tap, words):
        super()._send({"許可": "拒否", "拒否": "許可"}.get(tap, tap), words)


class Eager(pretend.PretendedApp):
    """Its button belongs to whatever question is the current one."""

    def do_strike(self, tap):
        self.card = self._cards()[-1]
        return super().do_strike(tap)


class Boastful(pretend.PretendedApp):
    """Always says that the answer was taken."""

    def do_status(self):
        return {**super().do_status(), "status": cases.TAKEN}


class Twice(pretend.PretendedApp):
    """Presses once more, with a new number, because no reply came at once."""

    def _send(self, tap, words):
        super()._send(tap, words)
        super()._send(tap, words)


@unittest.skipUnless(PROGRAM, "YEBISU_E2E_BELL names no yebisu-bell")
class RealProgramTests(unittest.TestCase):
    def conduct(self, kind, names):
        app = phone_e2e.Pretended()
        with tempfile.TemporaryDirectory() as work, contextlib.redirect_stdout(io.StringIO()):
            original, phone_e2e.PretendedApp = phone_e2e.PretendedApp, kind
            try:
                results = phone_e2e.conduct(Path(PROGRAM).resolve(), Path(work), app, names, 60)
            finally:
                phone_e2e.PretendedApp = original
            self.assertTrue(list(Path(work).glob("record/*.jsonl")))
        return {result["case"]: result["problems"] for result in results}

    def test_an_app_that_behaves(self):
        found = self.conduct(pretend.PretendedApp, [*cases.CASES, "notices"])
        self.assertEqual(found, {name: [] for name in ["pairing", *cases.CASES, "notices", "record", "app"]})

    def test_apps_that_do_not(self):
        self.assertIn("WRONG", self.conduct(Swapped, ["deny"])["deny"][0])
        self.assertTrue(any("WRONG" in text for text in self.conduct(Eager, ["replaced"])["replaced"]))
        self.assertTrue(self.conduct(Boastful, ["terminal-first"])["terminal-first"])
        self.assertTrue(self.conduct(Twice, ["allow"])["allow"])


if __name__ == "__main__":
    unittest.main()
