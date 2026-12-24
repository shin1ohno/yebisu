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

    def follow(self, tool="Bash", data=None):
        record = Record(str(self.path), tool, data or {"command": "touch x"}, self.now)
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
