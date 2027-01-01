"""Reading Claude Code's own record, in the shapes seen from 2.0.45 to 2.1.358."""

import datetime
import json
from pathlib import Path
import sys
import time
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

from support import HomeCase  # noqa: E402
from yebisu_ask.record import TAIL, Record  # noqa: E402

NO = "The user doesn't want to proceed with this tool use. The tool use was rejected."


class RecordCase(HomeCase):
    def setUp(self):
        super().setUp()
        self.path = self.home / "record.jsonl"
        self.path.touch()
        self.now = time.time()

    def at(self, seconds):
        return datetime.datetime.fromtimestamp(self.now + seconds, datetime.timezone.utc).isoformat().replace("+00:00", "Z")

    def add(self, seconds, end="\n", **line):
        with open(self.path, "a", encoding="utf-8") as out:
            out.write(json.dumps(dict(line, timestamp=self.at(seconds))) + end)

    def use(self, seconds=-0.1, identity="u1", name="Bash", data=None, **more):
        self.add(seconds, type="assistant", message={"content": [
            {"type": "tool_use", "id": identity, "name": name, "input": {"command": "touch x"} if data is None else data}]}, **more)

    def result(self, seconds, text, identity="u1", error=False, **more):
        self.add(seconds, type="user", message={"content": [
            {"type": "tool_result", "tool_use_id": identity, "content": text, "is_error": error}]}, **more)

    def follow(self, tool="Bash", data=None, helper=None):
        record = Record(str(self.path), tool, data or {"command": "touch x"}, self.now, helper, str(self.home))
        record.poll()
        return record

    def test_a_line_that_is_still_being_written(self):
        self.use(end="")
        text = self.path.read_text()
        self.path.write_text(text[:40])
        record = self.follow()
        self.assertEqual(record.asked, {})
        with open(self.path, "a", encoding="utf-8") as out:
            out.write(text[40:] + "\n")
        record.poll()
        self.assertEqual(list(record.asked), ["u1"])

    def test_the_hook_may_know_more_than_the_call_said(self):
        self.use(name="ExitPlanMode", data={"other": 1})
        self.use(name="ExitPlanMode", data={}, identity="u2")
        self.assertEqual(self.follow("ExitPlanMode", {"plan": "p"}).matching(), ["u2"])

    def test_the_path_and_the_letters_as_the_model_wrote_them(self):
        there = str(self.home)
        for given, seen in (("rel.txt", f"{there}/rel.txt"), ("~/t.txt", f"{there}/t.txt"), (" /etc/x ", "/etc/x"),
                            (f"{there}/か\u3099.txt", f"{there}/が.txt")):
            self.path.write_text("")
            self.use(name="Write", data={"file_path": given, "content": "x"})
            self.use(name="Write", data={"file_path": f"{there}/other", "content": "x"}, identity="u2")
            self.assertEqual(self.follow("Write", {"file_path": seen, "content": "x"}).matching(), ["u1"], given)

    def test_defaults_that_only_the_hook_sees(self):
        ask = {"question": "A?", "options": [{"label": "x"}, {"label": "y"}]}
        self.use(name="AskUserQuestion", data={"questions": [ask]})
        self.use(name="AskUserQuestion", data={"questions": [dict(ask, question="B?")]}, identity="u2")
        self.assertEqual(self.follow("AskUserQuestion", {"questions": [dict(ask, multiSelect=False)]}).matching(), ["u1"])

    def test_an_input_that_another_hook_rewrote(self):
        """Then every waiting call of the tool stands for the question: it closes late, never early."""
        self.use(-60, "old", data={"command": "before"})
        self.result(-50, "done", "old")
        self.use(identity="u1", data={"command": "one"})
        self.use(identity="u2", data={"command": "two"})
        self.use(5, identity="later", data={"command": "three"})
        record = self.follow(data={"command": "wrapped one"})
        self.assertEqual(record.matching(), ["u1", "u2"])
        self.add(1, type="call-started", toolUseId="u2")
        record.poll()
        self.assertFalse(record.closed())
        self.add(2, type="call-started", toolUseId="u1")
        record.poll()
        self.assertTrue(record.closed())

    def test_an_agent_of_a_workflow_has_a_record_of_its_own(self):
        main, folder = self.path, self.home / "session/subagents/workflows/wf_1"
        self.use(identity="main")
        self.add(1, type="call-started", toolUseId="main")
        record = self.follow(helper="a1")
        self.assertEqual((record.asked, record.closed()), ({}, False), "the main agent's calls are not this agent's")
        folder.mkdir(parents=True)
        self.path = folder / "agent-a1.jsonl"
        self.use(identity="own")
        self.path = main
        record = self.follow(helper="a1")
        self.assertEqual((record.matching(), record.closed()), (["own"], False))

    def test_the_call_is_found_behind_large_results(self):
        self.add(-3, type="assistant", message={"content": [{"type": "text", "text": "Look."}]})
        self.use(-2)
        for number in range(2):
            self.result(-1, "x" * TAIL, f"image-{number}")
        record = self.follow()
        self.assertEqual((record.matching(), record.said), (["u1"], "Look."))
        self.add(1, type="call-started", toolUseId="u1")
        record.poll()
        self.assertTrue(record.closed())

    def test_a_line_too_deep_to_read_is_left_out(self):
        self.path.write_text('{"type":"user","deep":' + "[" * 100_000 + "]" * 100_000 + "}\n")
        self.use()
        self.assertEqual(self.follow().matching(), ["u1"])

    def test_the_terminal_decided_just_before_the_answer_was_given(self):
        self.use()
        record = self.follow()
        self.result(0.1, NO, error=True, toolDenialKind="user-rejected")
        record.poll()
        for words, lasting in (([], False), (['"A?"="b"'], False), ([], True)):
            self.assertEqual(record.verdict("allow", words, self.now + 0.2, lasting), "superseded")

    def test_a_lasting_yes_was_used_only_if_the_hooks_row_says_so(self):
        for facts, said in (((), None), (("started",), None), (("started", "done"), "superseded"), (("started", "allow", "done"), "applied")):
            record = Record("", "Bash", {}, self.now)
            record.asked["u1"] = self.now - 1
            for fact in facts:
                record.fact("u1", fact, self.now + 1)
            self.assertEqual(record.verdict("allow", [], self.now, lasting=True), said, facts)

    def test_a_later_identical_call_is_another_request(self):
        self.use()
        self.use(10, "u2")
        record = self.follow()
        self.assertEqual(record.matching(), ["u1"])
        self.result(5, "done")
        record.poll()
        self.assertTrue(record.closed())

    def test_each_way_of_deciding_closes_it(self):
        for kind in ("started", "declined", "result"):
            self.path.write_text("")
            self.use()
            record = self.follow()
            self.assertFalse(record.closed())
            if kind == "started":
                self.add(1, type="call-started", toolUseId="u1")
            elif kind == "declined":
                self.add(1, type="declined-call", call={"id": "u1", "at": self.at(1), "message": NO})
            else:
                self.result(1, NO, error=True)
            record.poll()
            self.assertTrue(record.closed(), kind)

    def test_an_interrupted_row_and_an_old_result_do_not(self):
        self.use()
        self.result(-5, "x")
        self.use(identity="u2")
        self.result(1, NO, "u2", error=True, toolDenialKind="interrupted")
        self.assertFalse(self.follow().closed())

    def test_a_call_cut_off_with_an_earlier_session_does_not_keep_the_question_open(self):
        """The same command was waiting when the session was killed; it was resumed and asks again."""
        def message(identity):
            return {"id": identity, "content": [{"type": "tool_use", "id": f"call-{identity}", "name": "Bash", "input": {"command": "touch x"}}]}
        for repaired in (False, True):
            self.path.write_text("")
            self.add(-60, type="assistant", message=message("m1"))
            if repaired:
                self.result(-50, "[Tool call interrupted: ...]", "call-m1", error=True, toolDenialKind="interrupted")
            self.add(-0.1, type="assistant", message=message("m2"))
            record = self.follow()
            self.assertEqual(record.waiting(), ["call-m2"], repaired)
            self.add(1, type="assistant", message={"id": "m3", "content": [{"type": "text", "text": "a second terminal"}]})
            record.poll()
            self.assertFalse(record.closed())
            self.add(2, type="call-started", toolUseId="call-m2")
            record.poll()
            self.assertTrue(record.closed())

    def verdict(self, behavior, words, *facts):
        self.path.write_text("")
        self.use()
        for seconds, kind, *more in facts:
            if kind == "result":
                self.result(seconds, more[0], error=len(more) > 1)
            elif kind == "started":
                self.add(seconds, type="call-started", toolUseId="u1")
            else:
                self.add(seconds, type="attachment", attachment={
                    "type": "hook_permission_decision", "decision": kind, "toolUseID": "u1", "hookEvent": "PermissionRequest"})
        return self.follow().verdict(behavior, words, self.now + 1)

    def test_what_became_of_an_answer(self):
        for wanted, behavior, words, *facts in (
                (None, "allow", []),
                ("applied", "allow", [], (2, "started")),
                ("applied", "allow", [], (2, "result", "done")),
                ("superseded", "allow", [], (0.5, "started")),
                ("superseded", "allow", [], (2, "result", NO, True)),
                (None, "deny", ["my words"]),
                ("applied", "deny", ["my words"], (2, "deny"), (2, "result", "my words", True)),
                ("applied", "deny", ["my words"], (2, "result", "my words", True)),
                ("superseded", "deny", ["my words"], (2, "started")),
                ("superseded", "deny", ["my words"], (0.5, "started")),
                ("superseded", "deny", ["my words"], (2, "result", NO, True)),
                ("applied", "allow", ["SQLite"], (2, "result", 'The user answered: "DB"="SQLite"')),
                (None, "allow", ["SQLite"], (2, "started")),
                ("superseded", "allow", ["SQLite"], (2, "started"), (3, "result", 'The user answered: "DB"="Postgres"'))):
            self.assertEqual(self.verdict(behavior, words, *facts), wanted, (behavior, words, facts))

    def test_a_long_transcript_is_read_from_its_end(self):
        with open(self.path, "w", encoding="utf-8") as out:
            for _ in range(40_000):
                out.write(json.dumps({"type": "assistant", "message": {"content": [{"type": "text", "text": "x" * 80}]}}) + "\n")
        self.use()
        self.assertGreater(self.path.stat().st_size, 2 * TAIL)
        with mock.patch.object(Record, "line", autospec=True, side_effect=Record.line) as line:
            self.assertEqual(list(self.follow().asked), ["u1"])
        self.assertLess(line.call_count, 20_000)
