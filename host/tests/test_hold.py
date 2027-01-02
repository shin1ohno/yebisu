"""The whole hook: answers, and the ways a question ends."""

import json
import os
from pathlib import Path
import signal
import socket
import sys
import time
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

from hold_case import SECRET, HoldCase  # noqa: E402
from yebisu_ask import hold  # noqa: E402
from yebisu_ask.deck import Ended  # noqa: E402


class Answers(HoldCase):
    def test_an_answer_reaches_the_hook_and_the_record_settles_it(self):
        self.use("u1")
        hook = self.hook()
        card = self.card()
        self.assertEqual(sorted(card[1]), ["card", "id", "state", "v"])
        shown = json.loads(card[1]["card"])
        self.assertEqual((shown["question"]["context"], shown["agent_version"], shown["host"], shown["terminal"]),
                         ("Before I ask.", "9.9.9", "fake", None))
        self.assertEqual(shown["hold_until_ms"] - shown["created_ms"], (86400 - 300) * 1000)
        self.assertTrue(self.answer(card))
        self.assertEqual(self.output(hook), {"behavior": "allow"})
        self.assertEqual(self.card(state="received")[1]["answer_id"], "a1")
        self.record(type="call-started", toolUseId="u1")
        self.assertEqual(self.card(state="applied")[1]["choice"], "allow")
        self.until(lambda: not self.keepers(), "the keeper to end")

    def test_settled_in_the_terminal_the_hook_says_nothing(self):
        self.use("u1")
        hook = self.hook()
        card = self.card()
        self.record(type="call-started", toolUseId="u1")
        self.assertIsNone(self.output(hook))
        self.assertEqual(self.card(state="superseded")[1]["why"], "terminal")
        self.assertIsNone(self.answer(card), "the old version must conflict")

    def test_the_agent_took_another_answer_first(self):
        self.use("u1")
        hook = self.hook()
        self.answer(self.card(), "tell", text="no")
        self.assertEqual(self.output(hook), {"behavior": "deny", "message": "The owner said no to this and wrote:\nno"})
        self.record(type="call-started", toolUseId="u1")
        self.assertEqual({k: self.card(state="superseded")[1][k] for k in ("why", "answer_id")}, {"why": "terminal", "answer_id": "a1"})

    def test_an_older_record_has_only_results(self):
        self.use("u1")
        hook = self.hook()
        self.answer(self.card(), "stop")
        said = self.output(hook)
        self.assertEqual(sorted(said), ["behavior", "message"])
        self.result("u1", said["message"], toolDenialKind="permission-rule")
        self.card(state="applied")

    def test_what_happened_before_the_request_is_not_about_it(self):
        self.use("u0", moment=time.time() - 60)
        self.result("u0", "done", moment=time.time() - 50)
        self.use("u1")
        hook = self.hook()
        card = self.card()
        time.sleep(1)
        self.assertIsNone(hook.poll())
        self.answer(card)
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_a_second_terminal_on_the_session_does_not_close_the_question(self):
        self.use("u1")
        hook = self.hook()
        card = self.card()
        self.result("u1", "The user doesn't want to proceed with this tool use.", toolDenialKind="interrupted")
        time.sleep(1)
        self.assertIsNone(hook.poll())
        self.answer(card)
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_a_subagent_whose_transcript_moved(self):
        first, second = (self.transcript.parent / name / "subagents" for name in ("t", "after-clear"))
        first.mkdir(parents=True)
        self.use("u1", path=first / "agent-a7.jsonl")
        hook = self.hook(more={"agent_id": "a7"})
        card = self.card()
        self.assertEqual([c["key"] for c in json.loads(card[1]["card"])["choices"]], ["allow", "decline", "tell", "release"])
        second.mkdir(parents=True)
        os.rename(first / "agent-a7.jsonl", second / "agent-a7.jsonl")
        self.record(path=second / "agent-a7.jsonl", type="call-started", toolUseId="u1")
        self.assertIsNone(self.output(hook))
        self.card(state="superseded")

    def test_two_identical_questions_stay_until_both_are_decided(self):
        self.use("u1")
        self.use("u2")
        first = self.hook()
        self.card(0)
        second = self.hook()
        other = self.card(1)
        self.record(type="call-started", toolUseId="u1")
        time.sleep(1)
        self.assertEqual((first.poll(), second.poll()), (None, None))
        self.answer(other, "tell", text="no")
        self.assertEqual(self.output(second)["behavior"], "deny")
        self.result("u2", "The owner said no to this and wrote:\nno", toolDenialKind="permission-rule")
        self.card(1, state="applied")
        self.assertIsNone(self.output(first))
        self.card(0, state="superseded")

    def test_the_terminal_chose_another_option_than_the_deck(self):
        """The result repeats the question, so the words of an answer alone prove nothing."""
        ask = "Keep SQLite or move to Postgres?"
        data = {"questions": [{"question": ask, "header": "DB", "options": [{"label": "SQLite"}, {"label": "Postgres"}]}]}
        for said, state in (("SQLite", "superseded"), ("Postgres", "applied")):
            self.record(type="assistant", message={"content": [{"type": "tool_use", "id": said, "name": "AskUserQuestion", "input": data}]})
            hook = self.hook(tool="AskUserQuestion", data=data)
            card = self.card()
            self.answer(card, "answer", answers=[{"options": [1]}])
            self.assertEqual(self.output(hook)["updatedInput"]["answers"], {ask: "Postgres"})
            self.result(said, f'Your questions have been answered: "{ask}"="{said}". You can now continue.')
            self.card(state=state)
            self.core.documents.clear()

    def test_release_says_nothing(self):
        self.use("u1")
        hook = self.hook()
        self.answer(self.card(), "release")
        self.assertIsNone(self.output(hook))
        self.card(state="applied")


class Ends(HoldCase):
    def test_the_agent_kills_its_hook(self):
        for slot, number in enumerate((signal.SIGKILL, signal.SIGTERM, signal.SIGHUP)):
            hook = self.hook()
            self.card(slot)
            hook.send_signal(number)
            self.assertEqual(self.card(slot, state="superseded")[1]["why"], "gone")
            self.until(lambda: not self.keepers(), "the keeper to end")

    def test_the_end_is_written_once_the_core_is_back(self):
        self.use("u1")
        hook = self.hook()
        self.card()
        self.core.stop()
        self.record(type="call-started", toolUseId="u1")
        self.assertIsNone(self.output(hook))
        time.sleep(4)
        self.core.start()
        self.assertEqual(self.card(state="superseded")[1]["why"], "terminal")

    def test_an_answers_use_is_written_once_the_core_is_back(self):
        self.use("u1")
        hook = self.hook()
        self.answer(self.card())
        self.assertEqual(self.output(hook), {"behavior": "allow"})
        self.core.stop()
        self.record(type="call-started", toolUseId="u1")
        time.sleep(4)
        self.core.start()
        self.card(state="applied")

    def test_a_line_nobody_can_read_does_not_end_the_question(self):
        self.use("u1")
        hook = self.hook()
        card = self.card()
        with open(self.transcript, "a", encoding="utf-8") as out:
            out.write('{"type":"user","deep":' + "[" * 100_000 + "]" * 100_000 + "}\n")
        time.sleep(1.5)
        self.assertIsNone(hook.poll())
        self.answer(card)
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_a_decision_cut_off_in_the_middle_is_not_printed(self):
        path = self.home / "plan.md"
        path.write_text("x" * 300_000)
        hook = self.hook(tool="ExitPlanMode", data={"plan": "x" * 300_000, "planFilePath": str(path)})
        card = self.card()
        keeper = next(pid for pid in self.keepers() if pid != hook.pid)
        hook.send_signal(signal.SIGSTOP)
        self.answer(card, "plan-each")
        self.card(state="received")
        time.sleep(0.5)
        os.kill(keeper, signal.SIGKILL)
        hook.send_signal(signal.SIGCONT)
        self.assertEqual((hook.stdout.read(), hook.wait(5)), ("", 0))

    def test_the_agent_is_gone(self):
        hook = self.hook()
        self.card()
        self.agent.kill()
        self.agent.wait()
        self.assertIsNone(self.output(hook))
        self.assertEqual(self.card(state="superseded")[1]["why"], "gone")

    def test_nobody_reads_the_hooks_output_any_more(self):
        hook = self.hook()
        self.card()
        hook.stdout.close()
        hook.wait(5)
        self.assertEqual(self.card(state="superseded")[1]["why"], "gone")

    def test_output_that_only_cannot_be_written_back_to_is_no_hang_up(self):
        """Some versions close the other direction of the hook's output at once."""
        ours, theirs = socket.socketpair()
        theirs.shutdown(socket.SHUT_RD)
        with theirs:
            hook = self.hook(stdout=theirs)
        self.card()
        time.sleep(2.5)
        self.assertIsNone(hook.poll())
        ours.close()
        hook.wait(5)
        self.assertEqual(self.card(state="superseded")[1]["why"], "gone")

    def test_the_hold_ends_by_the_clock_on_the_wall(self):
        """The other clock stands still while a Mac sleeps."""
        life, alive = os.pipe()
        self.addCleanup(os.close, alive)
        request = {"tool_name": "Bash", "tool_input": {"command": SECRET}, "cwd": str(self.home)}
        with mock.patch.dict(os.environ, self.env()):
            keeper = hold.Keeper(request, self.agent.pid, None, life)
            keeper.around = (None, "", "", None)
            self.assertTrue(keeper.publish())
            keeper.started -= hold.HOLD + 1
            with self.assertRaises(Ended) as end:
                keeper.wait()
            self.assertIsNone(end.exception.state)
            keeper.finish(None)
            keeper.deck.offline()
        self.assertEqual(self.core.get("yebisu-ask-00")[0], None)

    def test_a_dead_keeper_is_swept_and_its_hook_ends(self):
        for answered, left in ((False, None), (True, "superseded")):
            hook = self.hook()
            card = self.until(lambda: next((c for c in map(self.peek, range(3)) if c), None), "a card")
            keepers = [pid for pid in self.keepers() if pid != hook.pid]
            for pid in keepers:
                os.kill(pid, signal.SIGKILL)
            self.assertIsNone(self.output(hook))
            if answered:
                self.answer(card)
            other = self.hook("echo another")
            self.until(lambda: "another" in json.dumps(self.core.documents), "the other card")
            value, _ = self.core.get(card[0])
            self.assertNotIn(SECRET, json.dumps(self.core.documents))
            if answered:
                self.assertEqual((value["state"], value["why"], value["answer_id"]), (left, "gone", "a1"))
            other.kill()
            self.until(lambda: not self.keepers(), "the keeper to end")
            self.core.documents.clear()

    def peek(self, number):
        value, version = self.core.get(f"yebisu-ask-{number:02d}")
        return isinstance(value, dict) and value["state"] == "open" and (f"yebisu-ask-{number:02d}", value, version)

    def test_a_plan_whose_file_changed_is_another_question(self):
        path = self.home / "plan.md"
        path.write_text("# A\n")
        hook = self.hook(tool="ExitPlanMode", data={"plan": "# A", "planFilePath": str(path)})
        first = self.card()
        path.write_text("# B\n")
        second = self.until(lambda: next((c for c in map(self.peek, range(3)) if c and c[1]["id"] != first[1]["id"]), None), "B")
        self.answer(second, "plan-each")
        self.assertEqual(self.output(hook)["updatedInput"]["plan"], "# B\n")

    def test_a_changed_plan_leaves_no_second_card_when_the_reply_is_lost(self):
        path = self.home / "plan.md"
        path.write_text("# A\n")
        hook = self.hook(tool="ExitPlanMode", data={"plan": "# A", "planFilePath": str(path)})
        self.card()
        self.core.lose_reply_to = "open"
        path.write_text("# B\n")
        time.sleep(3)
        shown = [c for c in map(self.peek, range(64)) if c]
        self.assertEqual(len(shown), 1)
        self.answer(shown[0], "plan-each")
        self.assertEqual(self.output(hook)["updatedInput"]["plan"], "# B\n")

    def test_a_file_that_does_not_hold_the_plan_is_none_of_the_decks_business(self):
        path = self.home / "secret"
        path.write_text("TOP-SECRET\n")
        self.hook(tool="ExitPlanMode", data={"plan": "# harmless", "planFilePath": str(path)})
        card = self.card()
        time.sleep(1)
        self.assertNotIn("TOP-SECRET", json.dumps(self.core.documents))
        shown = json.loads(self.core.get(card[0])[0]["card"])
        self.assertEqual([c["key"] for c in shown["choices"]], ["tell", "release"])
        self.assertIn(str(path), json.dumps(shown["question"]["extra"]))


class Quiet(HoldCase):
    def test_a_question_asked_while_the_core_is_down(self):
        """It waits for the core beside the agent's dialog, and starts one only inside Herdr, and only once."""
        self.core.stop()
        program = self.home / "bin/hc"
        program.parent.mkdir()
        program.write_text(f"#!/bin/sh\necho x >> {self.home}/started\n")
        program.chmod(0o755)
        path = f"{program.parent}:/usr/bin:/bin"
        began = time.monotonic()
        self.assertIsNone(self.output(self.hook(PATH=path, more={"agent_id": "a7"})), "nobody sees this dialog while it waits")
        self.assertLess(time.monotonic() - began, 5)
        outside = self.hook("echo outside", PATH=path)
        time.sleep(1.5)
        self.assertFalse((self.home / "started").exists(), "outside Herdr no core may be started")
        inside = self.hook("echo inside", PATH=path, HC_TERMINAL_ID="t1")
        time.sleep(5)
        self.assertEqual((outside.poll(), inside.poll()), (None, None))
        self.assertEqual((self.home / "started").read_text(), "x\n")
        self.core.start()
        for card in (self.card(0), self.card(1)):
            self.answer(card)
        self.assertEqual([self.output(hook) for hook in (outside, inside)], [{"behavior": "allow"}] * 2)

    def test_a_question_that_is_decided_before_a_core_comes(self):
        self.core.stop()
        self.use("u1")
        hook = self.hook()
        time.sleep(1.5)
        self.assertIsNone(hook.poll())
        self.record(type="call-started", toolUseId="u1")
        self.assertIsNone(self.output(hook))
        self.until(lambda: not self.keepers(), "the keeper to end")

    def test_every_failure_is_silent(self):
        for request in ("", "{", "[]", "5", '{"hook_event_name":"Stop"}',
                        '{"hook_event_name":"PermissionRequest","tool_name":"AskUserQuestion","tool_input":{"questions":[5]}}'):
            self.assertIsNone(self.output(self.hook(request=request)), request)
        self.assertIsNone(self.output(self.hook(CLAUDE_CODE_ENTRYPOINT="sdk-cli")))
        self.assertEqual(self.core.documents, {})

    def test_a_question_too_large_for_the_deck_stays_in_the_terminal(self):
        self.assertIsNone(self.output(self.hook("x" * 950_000)))
        self.assertEqual(self.core.documents, {})

    def test_the_oldest_settled_slot_is_used_last_of_all(self):
        for number in range(64):
            self.core.set(f"yebisu-ask-{number:02d}", {"v": 2, "id": str(number), "state": "applied", "at_ms": 1000 - number}, 0)
        self.hook()
        self.card(63)
        self.core.set("yebisu-ask-05", None, 1)
        self.hook()
        self.card(5)

    def test_no_file_holds_a_question(self):
        self.use("u1")
        hook = self.hook()
        self.answer(self.card(), "nothing like it")
        self.until(lambda: self.core.get("yebisu-ask-00")[1] == 3, "the question again")
        self.answer(self.card())
        self.assertEqual(self.output(hook), {"behavior": "allow"})
        self.assertIn("answer refused", self.log())
        for path in (self.home / ".local").rglob("*"):
            if path.is_file():
                self.assertNotIn("private-name", path.read_text())
        self.assertEqual(oct((self.home / ".local/state/yebisu-ask").stat().st_mode & 0o777), "0o700")
