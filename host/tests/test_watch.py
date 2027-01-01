"""`yebisu-ask watch` against a stand-in daemon and core."""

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
from fake_daemon import FakeDaemon  # noqa: E402
from support import HOST, HomeCase, real_locks  # noqa: E402

COMMAND = "item/commandExecution/requestApproval"
CHANGE = "item/fileChange/requestApproval"


class WatchCase(HomeCase):
    def setUp(self):
        super().setUp()
        self.core = FakeCore(self.home / "run/herdr-core/default.sock", f"test-{os.urandom(8).hex()}").start()
        self.addCleanup(shutil.rmtree, real_locks() / self.core.identity, True)
        self.addCleanup(self.core.stop)
        self.daemon = FakeDaemon(self.home / ".codex/app-server-control/app-server-control.sock", str(self.home)).start()
        self.addCleanup(self.daemon.stop)
        self.watching = None
        self.addCleanup(self.end)

    def end(self):
        if self.watching:
            self.watching.terminate()
            self.watching.wait(10)

    def watch(self):
        self.watching = subprocess.Popen(
            [sys.executable, "-B", str(HOST / "yebisu-ask"), "watch"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            env={"PATH": "/usr/bin:/bin:/usr/local/bin", "HOME": str(self.home), "XDG_RUNTIME_DIR": str(self.home / "run")})
        self.until(lambda: any(call[0] == "thread/loaded/list" for call in self.daemon.calls), "the watch to join")

    def until(self, check, what, seconds=15):
        limit = time.monotonic() + seconds
        while time.monotonic() < limit:
            found = check()
            if found:
                return found
            time.sleep(0.02)
        log = self.home / ".local/state/yebisu-ask/log"
        self.fail(f"not within {seconds} s: {what}; {self.core.documents}; {log.read_text() if log.exists() else ''}")

    def card(self, number=0, state="open"):
        name = f"yebisu-ask-{number:02d}"

        def look():
            value, version = self.core.get(name)
            return isinstance(value, dict) and value["state"] == state and (name, value, version)
        return self.until(look, f"{name} {state}")

    def answer(self, card, choice, **more):
        name, value, version = card
        return self.core.set(name, {"v": 2, "id": value["id"], "state": "answered", "answer": dict({"choice": choice}, **more),
                                    "answer_id": "a1", "from": "test",
                                    "shown_digest": hashlib.sha256(value["card"].encode()).hexdigest()}, version)

    def given(self, count=1):
        self.until(lambda: len(self.daemon.received) >= count, f"{count} answers to the daemon")
        return self.daemon.received[count - 1]

    def item(self, kind="commandExecution", identity="i0", **more):
        return dict({"type": kind, "id": identity, "status": "inProgress"}, **more)

    def done(self, item, **more):
        self.daemon.tell("item/completed", threadId="th", item=dict(item, **more))


class Answers(WatchCase):
    def test_a_yes_and_what_shows_that_it_was_used(self):
        self.watch()
        item = self.item()
        self.daemon.ask(0, COMMAND, item, command="/bin/bash -lc 'ls -a'", cwd=str(self.home), reason="Why?")
        card = self.card()
        shown = json.loads(card[1]["card"])
        self.assertEqual((shown["question"]["command"], shown["question"]["agent_note"], shown["question"]["context"], shown["session_name"]),
                         ("ls -a", "Why?", "Before I ask.", "work"))
        self.answer(card, "accept")
        self.assertEqual(self.given(), {"id": 0, "result": {"decision": "accept"}})
        self.card(state="received")
        self.daemon.resolve(0)
        self.assertEqual(self.card(state="applied")[1]["answer_id"], "a1")

    def test_a_no_counts_only_when_the_item_was_declined(self):
        self.watch()
        for number, (status, code, wanted) in enumerate((("declined", None, "applied"), ("completed", 0, "superseded"))):
            item = self.item(identity=f"i{number}")
            self.daemon.ask(number, COMMAND, item, command="ls")
            self.answer(self.card(number), "decline")
            self.given(number + 1)
            self.daemon.resolve(number)
            time.sleep(0.5)
            self.assertEqual(self.core.get(f"yebisu-ask-{number:02d}")[0]["state"], "received")
            self.done(item, status=status, exitCode=code)
            self.card(number, state=wanted)

    def test_words_go_into_the_turn_before_the_no(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        self.answer(self.card(), "tell", text="  - makeを使って\n  - b\n")
        self.assertEqual(self.given()["result"], {"decision": "decline"})
        method, steer = next(call for call in self.daemon.calls if call[0] == "turn/steer")
        self.assertEqual((steer["threadId"], steer["expectedTurnId"]), ("th", "tu"))
        self.assertIn("`ls`", steer["input"][0]["text"])
        self.assertTrue(steer["input"][0]["text"].endswith("\n  - makeを使って\n  - b\n"), "as typed")

    def test_refused_words_send_nothing_and_ask_again(self):
        self.daemon.refuse_steer = True
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        card = self.card()
        self.answer(card, "tell", text="no")
        self.until(lambda: self.core.get(card[0])[1] == card[2] + 3, "the question again")
        self.assertEqual(self.card()[1], card[1])
        self.assertEqual(self.daemon.received, [])
        self.answer(self.card(), "cancel")
        self.assertEqual(self.given()["result"], {"decision": "cancel"})

    def test_decided_at_the_terminal(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        card = self.card()
        self.daemon.resolve(0)
        self.assertEqual(self.card(state="superseded")[1]["why"], "terminal")
        self.assertIsNone(self.answer(card, "accept"))
        self.assertEqual(self.daemon.received, [])

    def test_an_answer_that_came_after_the_terminals_is_not_sent(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        card = self.card()
        self.watching.send_signal(signal.SIGSTOP)
        self.answer(card, "accept")
        self.daemon.resolve(0)
        self.watching.send_signal(signal.SIGCONT)
        self.card(state="superseded")
        self.assertEqual(self.daemon.received, [])

    def test_a_yes_right_before_the_terminal_stopped_the_turn(self):
        """A change then has no completed item, and a command has failed without an exit code. Both may have run or not."""
        self.watch()
        item = self.item("fileChange", changes=[{"path": "x", "kind": {"type": "add"}, "diff": "a\n"}])
        self.daemon.ask(0, CHANGE, item)
        self.answer(self.card(), "accept")
        self.given()
        self.daemon.resolve(0)
        self.daemon.tell("turn/completed", threadId="th", turn={"id": "tu", "status": "interrupted"})
        item = self.item(identity="i1")
        self.daemon.ask(1, COMMAND, item, command="ls")
        self.answer(self.card(1), "accept")
        self.given(2)
        self.daemon.resolve(1)
        self.done(item, status="failed", exitCode=None)
        time.sleep(3)
        self.assertEqual([self.core.get(f"yebisu-ask-0{n}")[0]["state"] for n in (0, 1)], ["received"] * 2)

    def test_a_change_that_began_before_the_watch_came(self):
        """Versions before 0.180 do not tell of it, and the request names no file."""
        self.daemon.old = True
        item = self.item("fileChange", changes=[{"path": "x", "kind": {"type": "add"}, "diff": "a\n"}])
        self.daemon.ask(0, CHANGE, item)
        self.watch()
        card = self.card()
        shown = json.loads(card[1]["card"])
        self.assertEqual(shown["question"]["files"][0]["hunks"][0]["lines"], [["+", "a"]])
        time.sleep(1)
        self.assertEqual(self.core.get(card[0]), card[1:], "it is up once, though the daemon sent it twice")
        self.answer(card, "accept")
        self.assertEqual(self.given(), {"id": 0, "result": {"decision": "accept"}})

    def test_changes_without_their_content_can_only_be_read(self):
        self.watch()
        self.daemon.ask(0, CHANGE)
        shown = json.loads(self.card()[1]["card"])
        self.assertEqual((shown["choices"], shown["question"]["files"]), ([], []))
        self.assertEqual([one["label"] for one in shown["terminal_only"]], ["Yes, and don't ask again for these files"])
        time.sleep(0.5)
        self.assertLess(sum(call[0] == "thread/resume" for call in self.daemon.calls), 4, "it is looked for once")
        item = self.item("fileChange", "i1", changes=[{"path": "/etc/x", "kind": {"type": "add"}, "diff": "a\n"}])
        self.daemon.ask(1, CHANGE, item)
        shown = json.loads(self.card(1)[1]["card"])
        self.assertEqual(shown["question"]["warnings"], [{"code": "outside_project", "path": os.path.realpath("/etc/x")}])
        self.assertEqual([c["key"] for c in shown["choices"]], ["accept", "decline", "cancel", "tell"])

    def test_a_plan_waits_as_long_as_nothing_else_begins(self):
        self.daemon.last_item = {"type": "plan", "id": "p", "text": "# 計画"}
        self.watch()
        card = self.card()
        shown = json.loads(card[1]["card"])
        self.assertEqual((shown["question"]["kind"], shown["question"]["body"], shown["choices"]), ("plan", "# 計画", []))
        self.answer(card, "accept")
        self.until(lambda: self.core.get(card[0])[1] == card[2] + 2, "the card again")
        self.assertEqual(self.daemon.received, [])
        self.daemon.tell("thread/status/changed", threadId="th", status={"type": "active", "activeFlags": []})
        self.card(state="superseded")

    def test_requests_that_are_no_question_get_no_card_and_no_reply(self):
        self.watch()
        self.daemon.ask(0, "account/chatgptAuthTokens/refresh")
        self.daemon.ask(1, "item/tool/call", tool="x")
        self.daemon.ask(2, COMMAND, command=5, additionalPermissions="odd")
        self.daemon.ask(3, COMMAND, self.item(identity="i3"), command="ls")
        self.assertIn("ls", self.card()[1]["card"])
        self.assertEqual(self.daemon.received, [])


class Connections(WatchCase):
    def test_a_question_that_waited_before_the_watch_began(self):
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        self.watch()
        self.card()

    def test_a_broken_connection_to_the_same_daemon(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        card = self.card()
        self.daemon.drop()
        time.sleep(3)
        self.assertEqual(self.core.get(card[0]), (card[1], card[2]))
        self.answer(card, "accept")
        self.assertEqual(self.given()["id"], 0)

    def test_a_question_that_does_not_come_back(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        self.card()
        self.daemon.pending.clear()
        self.daemon.drop()
        self.assertEqual(self.card(state="superseded")[1]["why"], "gone")

    def test_a_daemon_that_is_gone(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        card = self.card()
        self.daemon.stop()
        self.answer(card, "accept")
        self.assertEqual(self.card(state="superseded")[1]["why"], "gone")
        self.assertEqual(self.daemon.received, [])

    def test_the_core_comes_later(self):
        self.core.stop()
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        time.sleep(1.5)
        self.core.start()
        self.card()

    def test_the_end_is_written_once_the_core_is_back(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        self.card()
        self.core.stop()
        self.daemon.resolve(0)
        time.sleep(2)
        self.core.start()
        self.assertEqual(self.card(state="superseded")[1]["why"], "terminal")

    def test_a_question_written_without_a_reply_is_up_once(self):
        self.core.lose_reply_to = "open"
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        card = self.card()
        time.sleep(2)
        self.assertEqual([name for name in self.core.documents if self.core.get(name)[0]], ["yebisu-ask-00"])
        self.answer((card[0], *self.core.get(card[0])), "accept")
        self.assertEqual(self.given()["result"], {"decision": "accept"})

    def test_only_one_watch_and_its_end_closes_the_cards(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        self.card()
        second = subprocess.run([sys.executable, "-B", str(HOST / "yebisu-ask"), "watch"], timeout=10,
                                env={"PATH": os.environ["PATH"], "HOME": str(self.home)})
        self.assertEqual(second.returncode, 0)
        self.assertIsNone(self.watching.poll())
        self.watching.terminate()
        self.watching.wait(10)
        self.assertEqual(self.card(state="superseded")[1]["why"], "gone")

    def busy_seconds(self):
        """The processor time the watch has used. `ps` prints [[dd-]hh:]mm:ss, with a fraction on macOS."""
        out = subprocess.run(["ps", "-o", "time=", "-p", str(self.watching.pid)], capture_output=True, text=True).stdout.strip()
        total = 0
        for part in out.replace("-", ":").split(":"):
            total = total * 60 + float(part)
        return total

    def test_it_rests_when_the_deck_changes_and_nobody_asks(self):
        self.watch()
        self.core.set("yebisu-ask-07", {"v": 2, "id": "other", "state": "received"}, 0)
        self.core.set("somebody-else", {"x": 1}, 0)
        time.sleep(1)
        before = self.busy_seconds()
        time.sleep(6)
        self.assertLessEqual(self.busy_seconds() - before, 1)

    def test_a_thread_that_asks_nothing_is_let_go(self):
        self.watch()
        self.daemon.ask(0, COMMAND, self.item(), command="ls")
        self.card()
        self.daemon.resolve(0)
        self.until(lambda: ("thread/unsubscribe", {"threadId": "th"}) in self.daemon.calls, "the thread to be let go", 20)
