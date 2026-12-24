"""The whole hook against a stand-in core and a transcript written by the test."""

import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

from fake_core import FakeCore  # noqa: E402
from support import HOST, HomeCase, real_locks  # noqa: E402

SECRET = "touch /tmp/private-name"


def stamp(moment=None):
    moment = time.time() if moment is None else moment
    return datetime.datetime.fromtimestamp(moment, datetime.timezone.utc).isoformat().replace("+00:00", "Z")


class HoldCase(HomeCase):
    def setUp(self):
        super().setUp()
        self.core = FakeCore(self.home / "run/herdr-core/default.sock", f"test-{os.urandom(8).hex()}").start()
        self.addCleanup(shutil.rmtree, real_locks() / self.core.identity, True)
        self.addCleanup(self.core.stop)
        self.program = self.home / "yebisu-ask"
        self.program.symlink_to(HOST / "yebisu-ask")
        self.transcript = self.home / "p/t.jsonl"
        self.transcript.parent.mkdir()
        self.transcript.touch()
        self.agent = subprocess.Popen(["sleep", "300"])
        self.hooks = []
        self.addCleanup(self.end)

    def end(self):
        self.agent.kill()
        self.agent.wait()
        for hook in self.hooks:
            hook.kill()
            hook.wait()
            hook.stdout.close()
            hook.stderr.close()
        self.until(lambda: not self.keepers(), "keepers to end")

    def keepers(self):
        """The hooks and keepers of this test: they run under a name in its own home."""
        shown = subprocess.run(["ps", "axww", "-o", "pid=", "-o", "command="], capture_output=True, text=True, errors="replace").stdout
        return [int(line.split()[0]) for line in shown.splitlines() if f"{self.program} hook claude" in line]

    def env(self, **more):
        return dict({"PATH": "/usr/bin:/bin:/usr/local/bin", "HOME": str(self.home), "XDG_RUNTIME_DIR": str(self.home / "run"),
                     "CLAUDE_PID": str(self.agent.pid)}, **more)

    def hook(self, command=SECRET, request=None, tool="Bash", data=None, more=None, **env):
        if request is None:
            request = json.dumps(dict({
                "hook_event_name": "PermissionRequest", "session_id": "s", "transcript_path": str(self.transcript),
                "cwd": str(self.home), "tool_name": tool, "tool_input": data or {"command": command}}, **(more or {})))
        hook = subprocess.Popen([sys.executable, "-B", str(self.program), "hook", "claude"], env=self.env(**env),
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.hooks.append(hook)
        hook.stdin.write(request)
        hook.stdin.close()
        return hook

    def record(self, moment=None, path=None, **line):
        with open(path or self.transcript, "a", encoding="utf-8") as out:
            out.write(json.dumps(dict(line, timestamp=stamp(moment))) + "\n")

    def use(self, identity, command=SECRET, moment=None, path=None):
        self.record(moment, path, type="assistant", version="9.9.9", message={"content": [
            {"type": "text", "text": "Before I ask."},
            {"type": "tool_use", "id": identity, "name": "Bash", "input": {"command": command}}]})

    def result(self, identity, text, moment=None, **more):
        self.record(moment, type="user", message={"content": [
            dict({"type": "tool_result", "tool_use_id": identity, "content": text}, is_error=bool(more))]}, **more)

    def until(self, check, what, seconds=15):
        limit = time.monotonic() + seconds
        while time.monotonic() < limit:
            found = check()
            if found:
                return found
            time.sleep(0.02)
        self.fail(f"not within {seconds} s: {what}; {self.core.documents}; {self.log()}")

    def log(self):
        path = self.home / ".local/state/yebisu-ask/log"
        return path.read_text() if path.exists() else ""

    def card(self, number=0, state="open", other_than=None):
        """(name, document, version) of a slot in this state."""
        name = f"yebisu-ask-{number:02d}"

        def look():
            value, version = self.core.get(name)
            found = isinstance(value, dict) and value["state"] == state and value["id"] != other_than
            return found and (name, value, version)
        return self.until(look, f"{name} {state}")

    def answer(self, card, choice="allow", over=None, **more):
        name, value, version = card
        return self.core.set(name, dict({
            "v": 2, "id": value["id"], "state": "answered", "answer": dict({"choice": choice}, **more), "answer_id": "a1",
            "shown_digest": hashlib.sha256(value["card"].encode()).hexdigest(), "from": "test"}, **(over or {})), version)

    def output(self, hook, seconds=10):
        hook.wait(seconds)
        self.assertEqual((hook.returncode, hook.stderr.read()), (0, ""))
        text = hook.stdout.read()
        return json.loads(text)["hookSpecificOutput"]["decision"] if text else None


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

    def test_release_says_nothing(self):
        self.use("u1")
        hook = self.hook()
        self.answer(self.card(), "release")
        self.assertIsNone(self.output(hook))
        self.card(state="applied")


class Claims(HoldCase):
    def test_an_answer_taken_back_is_not_given(self):
        """The keeper stands still while the owner writes and takes back; then the slot holds the question again."""
        hook = self.hook()
        card = self.card()
        keeper = next(pid for pid in self.keepers() if pid != hook.pid)
        os.kill(keeper, signal.SIGSTOP)
        version = self.answer(card)
        self.assertTrue(self.core.set(card[0], card[1], version))
        os.kill(keeper, signal.SIGCONT)
        time.sleep(1)
        self.assertIsNone(hook.poll())
        again = self.card()
        self.assertEqual(again[1], card[1])
        self.answer(again, "tell", text="second")
        self.assertIn("second", self.output(hook)["message"])

    def test_a_lost_reply_to_the_claim(self):
        hook = self.hook()
        card = self.card()
        self.core.lose_reply_to = "received"
        self.answer(card)
        self.assertEqual(self.output(hook), {"behavior": "allow"})
        self.assertIsNone(self.core.lose_reply_to)

    def test_the_core_goes_away_with_the_answer_and_comes_back(self):
        hook = self.hook()
        card = self.card()
        self.core.stop()
        self.answer(card)
        time.sleep(1.5)
        self.assertIsNone(hook.poll())
        self.core.start()
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_restored_documents_and_another_core(self):
        hook = self.hook()
        card = self.card()
        self.core.documents.clear()
        self.core.set("yebisu-ask-00", {"v": 2, "id": "older", "state": "applied", "at_ms": 1}, 0)
        self.assertEqual(self.card(other_than="older")[1], card[1])
        self.core.stop()
        self.core.documents.clear()
        self.core.identity += "-new"
        self.addCleanup(shutil.rmtree, real_locks() / self.core.identity, True)
        self.core.start()
        self.answer(self.card())
        self.assertEqual(self.output(hook), {"behavior": "allow"})

    def test_a_hidden_dialog_goes_back_when_the_deck_is_gone(self):
        seen, hidden = self.hook(), self.hook(more={"agent_id": "a7"})
        self.card(1)
        self.core.stop()
        self.assertIsNone(self.output(hidden, 16))
        self.assertIsNone(seen.poll(), "a dialog on the screen can wait")


class Ends(HoldCase):
    def test_the_agent_kills_its_hook(self):
        for slot, number in enumerate((signal.SIGKILL, signal.SIGTERM, signal.SIGHUP)):
            hook = self.hook()
            self.card(slot)
            hook.send_signal(number)
            self.assertEqual(self.card(slot, state="superseded")[1]["why"], "gone")
            self.until(lambda: not self.keepers(), "the keeper to end")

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


class Quiet(HoldCase):
    def test_without_a_core_nothing_happens_and_none_is_started(self):
        self.core.stop()
        program = self.home / "bin/hc"
        program.parent.mkdir()
        program.write_text(f"#!/bin/sh\ntouch {self.home}/started\n")
        program.chmod(0o755)
        path = f"{program.parent}:/usr/bin:/bin"
        self.assertIsNone(self.output(self.hook(PATH=path)))
        self.assertFalse((self.home / "started").exists(), "outside Herdr no core may be started")
        self.assertIsNone(self.output(self.hook(PATH=path, HC_TERMINAL_ID="t1")))
        self.assertTrue((self.home / "started").exists())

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
