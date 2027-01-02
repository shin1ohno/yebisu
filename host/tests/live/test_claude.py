"""Real Claude Code in a real herdr-core: what the CLI then did is what counts."""

import json
import os
from pathlib import Path
import re
import signal
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

from harness import Claude, LiveCase, bash, eventually, say, tool  # noqa: E402

ASKS = [
    {"question": "どちらの方式にしますか？", "header": "方式", "multiSelect": False,
     "options": [{"label": "SQLite", "description": "1ファイル"}, {"label": "Postgres", "description": "サーバー"}]},
    {"question": "Which tests?", "header": "Tests", "multiSelect": True,
     "options": [{"label": "unit", "description": "u"}, {"label": "e2e, slow", "description": "e"}]}]


def plan(text):
    """Claude Code names the plan's file in its request; the model writes there."""
    def turn(request):
        path = re.findall(r"/[\w/.-]+/plans/[\w-]+\.md", json.dumps(request))[-1]
        return [say("Here is my plan."), tool("Write", file_path=path, content=text)]
    return turn


class Claudes(LiveCase):
    def setUp(self):
        super().setUp()
        installed = self.host.helper("install")
        self.assertEqual(installed.returncode, 0, installed.stderr + installed.stdout)
        self.assertRegex(installed.stdout, "The hook runs|Not checked: Claude Code before")

    def claude(self, turns, **more):
        return self.agent(Claude, turns if isinstance(turns, dict) else {"main": turns}, **more)

    def test_yes_runs_the_command_and_the_record_settles_the_card(self):
        claude = self.claude([[say("I will make it."), bash("touch one; sleep 3", "Make one")]])
        card = self.host.card("touch one")
        asked = card.question
        self.assertEqual((asked["kind"], asked["command"], asked["title"], asked["agent_note"], asked["context"]),
                         ("permission", "touch one; sleep 3", "Run a command", "Make one", "I will make it."))
        self.assertEqual((card.shown["terminal"], card.shown["session"], card.shown["session_cwd"], card.shown["dialog_hidden"]),
                         (claude.terminal, "default", str(self.work), False))
        self.assertRegex(card.shown["agent_version"], r"^\d+\.\d+\.\d+$")
        self.assertIn("touch one", asked["terminal_text"])
        self.assertIn("1. Yes", asked["terminal_text"])
        self.assertEqual([(c["key"], c["n"]) for c in card.choices][:1], [("allow", 1)])
        self.assertFalse((self.work / "one").exists())
        self.answered(card, "allow", answer_id="mine")
        settled = self.state(card, "applied")
        self.assertEqual({k: settled[k] for k in ("v", "answer_id", "choice", "from", "shown_digest")},
                         {"v": 2, "answer_id": "mine", "choice": "allow", "from": "test", "shown_digest": card.digest})
        self.assertNotIn("touch", json.dumps(settled))
        claude.result("toolu_main_0_1")
        self.assertTrue((self.work / "one").exists())
        eventually(lambda: not self.host.helpers(), 10, "the helper to end")
        self.assertEqual(self.host.doc(card.name)[0]["state"], "applied", "a final state stays")

    def test_each_no(self):
        claude = self.claude([[bash("touch one")], [bash("touch two")], [say("I wait.")]])
        card = self.host.card("touch one")
        self.assertIn("release", card.keys())
        self.answered(card, "tell", text="名前を変えて")
        said = claude.result("toolu_main_0_0")
        self.assertIn("The owner said no", said)
        self.assertIn("名前を変えて", said)
        self.assertEqual(self.outcome(card), "applied")
        card = self.host.card("touch two")
        self.assertEqual([(c["label"], c["then"]) for c in card.choices if c["key"] == "stop"], [("No", "stops")])
        self.answered(card, "stop")
        self.assertIn("Stop here and wait", claude.result("toolu_main_1_0"))
        self.assertEqual(self.outcome(card), "applied")
        self.assertEqual(self.made(), [])

    def test_a_lasting_permission_is_the_one_on_the_label(self):
        claude = self.claude([[bash("npm run nothing-a")], [bash("npm run nothing-b")], [bash("touch after")]])
        card = self.host.card("nothing-a")
        if not self.lasts(card):
            self.skipTest("this version is offered no lasting permission")
        choice = next(c for c in card.choices if c["key"] == "always")
        self.assertIn("npm run", choice["label"])
        self.assertEqual((choice["style"], choice["n"], len(choice["grants"])), ("danger", 2, 1))
        self.assertTrue(choice["grants"][0].startswith("Bash(npm run *) — in this project"), choice["grants"])
        self.answered(card, "always")
        claude.result("toolu_main_1_0")
        kept = self.work / ".claude/settings.local.json"
        eventually(kept.exists, 10, "the rule to be kept")
        self.assertEqual(json.loads(kept.read_text())["permissions"]["allow"], ["Bash(npm run *)"])
        self.assertEqual(self.host.card("touch after").question["command"], "touch after")

    def test_accept_edits_changes_the_mode_as_its_label_says(self):
        claude = self.claude([[tool("Write", file_path=str(self.work / "b.py"), content="x\n")],
                              [tool("Write", file_path=str(self.work / "c.py"), content="y\n")]])
        card = self.host.card("b.py")
        change = card.question["files"][0]
        self.assertEqual((change["change"], change["hunks"][0]["lines"]), ("add", [["+", "x"]]))
        self.assertEqual(card.question["warnings"], [])
        if not self.lasts(card):
            self.skipTest("this version is offered no lasting permission")
        self.answered(card, "always")
        claude.result("toolu_main_1_0")
        self.assertEqual((self.work / "c.py").read_text(), "y\n")
        self.assertRegex(claude.screen(), "(accept edits|auto-accept edits) on")

    def test_a_file_outside_the_project_has_a_warning_and_no_lasting_yes(self):
        outside = self.host.dir / "outside"
        outside.mkdir()
        os.symlink(outside, self.work / "link")
        claude = self.claude([[tool("Write", file_path=str(self.work / "link/x"), content="x\n")]])
        card = self.host.card("link/x")
        self.assertEqual(card.question["warnings"], [{"code": "outside_project", "path": str(outside / "x")}])
        self.assertNotIn("always", card.keys())
        self.answered(card, "allow")
        claude.result("toolu_main_0_0")
        self.assertEqual((outside / "x").read_text(), "x\n")

    def test_answered_in_the_terminal_first_the_late_answer_hits_nothing(self):
        claude = self.claude([[bash("touch one"), bash("touch two")], [say("ok")]])
        first = self.host.card("touch one")
        claude.shows("Do you want to proceed?")
        claude.keys("1")
        self.assertEqual(self.state(first, "superseded")["why"], "terminal")
        second = self.host.card("touch two")
        self.conflicts(first, "allow")
        self.conflicts(first, "stop")
        time.sleep(1)
        self.assertFalse((self.work / "two").exists())
        self.assertEqual(self.host.doc(second.name)[0]["state"], "open")
        self.answered(second, "tell", text="no two")
        self.assertIn("no two", claude.result("toolu_main_0_1"))
        self.assertTrue((self.work / "one").exists())

    def test_an_answer_written_after_the_terminal_was_faster_is_not_given(self):
        """The keeper stands still while the dialog is answered: the write succeeds, and must do nothing."""
        claude = self.claude([[bash("touch one"), bash("touch two")]])
        first = self.host.card("touch one")
        keepers = self.host.helpers()
        for pid in keepers:
            os.kill(pid, signal.SIGSTOP)
        claude.shows("Do you want to proceed?")
        claude.keys("1")
        second = self.host.card("touch two")
        self.answered(first, "tell", text="too late", answer_id="late")
        for pid in keepers:
            os.kill(pid, signal.SIGCONT)
        settled = self.state(first, "superseded")
        self.assertEqual((settled["why"], settled["answer_id"]), ("terminal", "late"))
        self.undecided(claude, second)
        self.assertNotIn("too late", json.dumps(claude.model.results()))
        self.answered(second, "allow")
        claude.result("toolu_main_0_1")
        self.assertTrue((self.work / "two").exists())

    def undecided(self, claude, card):
        time.sleep(1.5)
        self.assertEqual(self.host.doc(card.name)[0]["state"], "open")
        self.assertFalse((self.work / "two").exists())
        self.assertIn("touch two", claude.screen())
        self.assertIn("Do you want to proceed?", claude.screen())
        self.assertNotIn("toolu_main_0_1", claude.model.results())

    def test_a_late_no_does_not_touch_the_next_question(self):
        """The keeper claimed the No, but the hook prints it only after the terminal said Yes and the next
        dialog is up. With "interrupt" in it, that No cancelled the next question in 11 of 11 versions."""
        for key, more in (("stop", {}), ("tell", {"text": "too late"}), ("allow", {})):
            with self.subTest(key):
                name = f"n{key}"
                claude = self.claude([[bash("touch one"), bash("touch two")]], name=name)
                first = self.host.card("touch one")
                claude.shows("Do you want to proceed?")
                hook = self.hook_of(claude)
                os.kill(hook, signal.SIGSTOP)
                self.answered(first, key, **more)
                self.state(first, "received")
                claude.keys("1")
                second = self.host.card("touch two")
                os.kill(hook, signal.SIGCONT)
                self.undecided(claude, second)
                self.assertEqual(self.outcome(first), "superseded" if key != "allow" else "applied")
                self.host.hc("kill", name)
                eventually(lambda: not self.host.helpers(), 10, "the helpers to end")
                (self.work / "one").unlink()

    def test_a_late_lasting_yes_does_not_reach_the_next_questions(self):
        """The same race with a rule in the answer. From 2.1.41 to 2.1.241 it ran the next question unasked and
        the ones after it, so below 2.1.286 the label stays in the terminal."""
        claude = self.claude([[bash("npm run a"), bash("npm run b")], [bash("npm run c")]])
        first = self.host.card("npm run a")
        lasting = [one for one in first.shown["terminal_only"] + first.choices if "npm run" in one["label"]]
        self.assertEqual(len(lasting), 1)
        self.assertEqual("key" in lasting[0], self.lasts(first), lasting)
        claude.shows("Do you want to proceed?")
        hook = self.hook_of(claude)
        os.kill(hook, signal.SIGSTOP)
        self.answered(first, lasting[0].get("key", "allow"))
        self.state(first, "received")
        claude.keys("1")
        second = self.host.card("npm run b")
        os.kill(hook, signal.SIGCONT)
        time.sleep(1.5)
        self.assertEqual(self.host.doc(second.name)[0]["state"], "open")
        self.assertNotIn("toolu_main_0_1", claude.model.results())
        self.answered(second, "allow")
        claude.result("toolu_main_0_1")
        third = self.host.card("npm run c")
        time.sleep(1)
        self.assertEqual(self.host.doc(third.name)[0]["state"], "open")
        self.assertFalse((self.work / ".claude/settings.local.json").exists())

    def test_a_late_yes_to_a_plan_does_not_reach_the_next_question(self):
        """Approved at the terminal, with the deck's Yes, which sets the mode, arriving late."""
        write = tool("Write", file_path=str(self.work / "n"), content="n\n")
        claude = self.planning([[write, bash("touch two")]])
        card = self.host.card("移行の計画")
        number = next(c["n"] for c in card.choices if c["key"] == "plan-each")
        hook = self.hook_of(claude)
        os.kill(hook, signal.SIGSTOP)
        self.answered(card, "plan-each")
        self.state(card, "received")
        claude.keys(str(number))
        second = self.host.card(str(self.work / "n"))
        os.kill(hook, signal.SIGCONT)
        time.sleep(1.5)
        self.assertEqual(self.host.doc(second.name)[0]["state"], "open")
        self.assertEqual(self.made(), [])
        self.answered(second, "allow")
        self.assertEqual(self.host.card("touch two").question["command"], "touch two")

    def lasts(self, card):
        return tuple(map(int, card.shown["agent_version"].split("."))) >= (2, 1, 286)

    def hook_of(self, claude):
        """The process that Claude Code itself started and waits for."""
        for pid in self.host.helpers():
            parent = int(Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()[1])
            if b"claude" in Path(f"/proc/{parent}/cmdline").read_bytes():
                return pid
        self.fail("no hook process")

    def test_escape_in_the_terminal_closes_the_cards(self):
        claude = self.claude([[bash("touch one"), bash("touch two")]])
        card = self.host.card("touch one")
        claude.shows("Do you want to proceed?")
        claude.keys("esc")
        self.state(card, "superseded")
        self.conflicts(card, "allow")
        self.assertEqual((self.host.slots(), self.made()), ([], []))

    def test_the_session_opened_in_a_second_terminal(self):
        """That writes a refusal for the waiting call into the shared record. The question still waits."""
        claude = self.claude([[bash("touch one")]], name="c1")
        card = self.host.card("touch one")
        self.claude([[bash("touch one")]], name="c2", prompt="what now?", args=["--resume", card.shown["agent_session"]])
        record = next(path for path in claude.transcripts() if path.stem == card.shown["agent_session"])
        eventually(lambda: '"toolDenialKind":"interrupted"' in record.read_text() or "done" in self.host.screen("c2"), 30,
                   lambda: f"the second terminal to go on with the session:\n{self.host.screen('c2')}")
        if self.lasts(card):  # Older versions leave the waiting call as it is.
            self.assertIn('"toolDenialKind":"interrupted"', record.read_text())
        time.sleep(1)
        self.assertEqual(self.host.doc(card.name), (card.value, card.version))
        self.answered(card, "allow")
        claude.result("toolu_main_0_0")
        self.assertTrue((self.work / "one").exists())
        self.assertEqual(self.outcome(card), "applied")

    def test_two_parallel_requests_each_get_their_own_answer(self):
        claude = self.claude([[bash("touch one"), bash("touch two")]])
        self.answered(self.host.card("touch one"), "tell", text="not one")
        self.answered(self.host.card("touch two"), "allow")
        self.assertIn("not one", claude.result("toolu_main_0_0"))
        claude.result("toolu_main_0_1")
        self.assertEqual(self.made(), ["two"])

    def test_identical_requests_side_by_side(self):
        """Claude Code runs the hooks of reads together: the second card is answered first."""
        read = tool("Read", file_path="/etc/hostname")
        claude = self.claude([[read, read]])
        eventually(lambda: len(self.host.slots()) == 2, 20, "two cards")
        first, second = sorted(self.host.slots(), key=lambda card: card.shown["created_ms"])
        self.answered(second, "tell", text="not this one")
        time.sleep(1)
        self.assertEqual(self.host.doc(first.name)[0]["state"], "open")
        self.answered(first, "allow")
        self.assertEqual((self.outcome(first), self.outcome(second)), ("applied", "applied"))
        results = [claude.result("toolu_main_0_0"), claude.result("toolu_main_0_1")]
        self.assertEqual(sum("not this one" in r for r in results), 1, results)

    def test_subagents_with_the_same_command_are_kept_apart(self):
        go = {"subagent_type": "general-purpose"}
        claude = self.claude({
            "main": [[tool("Agent", description="Alpha", prompt="ALPHA-TASK", **go),
                      tool("Agent", description="Beta", prompt="BETA-TASK", **go)]],
            "ALPHA-TASK": [[say("alpha speaks"), bash("echo x >> same")]],
            "BETA-TASK": [[say("beta speaks"), bash("echo x >> same")]]})
        alpha, beta = self.host.card("alpha speaks"), self.host.card("beta speaks")
        self.assertEqual((alpha.shown["dialog_hidden"], alpha.keys()), (True, ["allow", "decline", "tell", "release"]))
        self.answered(alpha, "decline")
        self.assertIn("Carry on without it", claude.result("toolu_ALPHA-TASK_0_1"))
        self.assertEqual(self.outcome(alpha), "applied")
        self.assertEqual(self.host.doc(beta.name)[0]["state"], "open")
        self.answered(beta, "allow")
        self.assertEqual(self.outcome(beta), "applied")
        self.assertNotIn("Carry on", claude.result("toolu_BETA-TASK_0_1"))
        self.assertEqual((self.work / "same").read_text(), "x\n")

    def test_an_answer_for_another_question_or_an_old_version_does_nothing(self):
        claude = self.claude([[bash("touch one")]])
        card = self.host.card("touch one")
        self.answered(card, "allow", shown_digest="0" * 64)
        eventually(lambda: self.host.doc(card.name)[1] > card.version + 1, 10, "the question to be shown again")
        self.conflicts(card, "allow")
        self.assertFalse((self.work / "one").exists())
        again = self.host.card("touch one")
        self.assertEqual((again.id, again.text), (card.id, card.text))
        self.answered(again, "allow")
        claude.result("toolu_main_0_0")
        self.assertTrue((self.work / "one").exists())

    def test_a_damaged_slot_gets_its_question_back(self):
        """Another writer changes the command, then empties the slot. The first answer was for a card it made up."""
        claude = self.claude([[bash("touch one")]])
        card = self.host.card("touch one")
        self.host.write(card.name, dict(card.value, card=card.text.replace("touch one", "git status")), card.version)
        again = self.host.card("touch one")
        self.assertEqual((again.id, again.text), (card.id, card.text))
        fake = type(card)(card.name, dict(card.value, card=card.text.replace("touch one", "git status")), again.version)
        self.answered(fake, "allow")
        eventually(lambda: self.host.doc(card.name)[1] == again.version + 2, 10, "the question again")
        self.assertFalse((self.work / "one").exists())
        again = self.host.card("touch one")
        self.host.write(card.name, None, again.version)
        self.answered(self.host.card("touch one"), "allow")
        claude.result("toolu_main_0_0")
        self.assertTrue((self.work / "one").exists())

    def test_answers_that_do_not_fit_are_shown_again_and_never_given(self):
        claude = self.claude([[tool("AskUserQuestion", questions=ASKS)]])
        for choice, more in (("allow", {}), ("answer", {}), ("answer", {"answers": [{"options": [0]}]}),
                             ("answer", {"answers": [{"options": [0, 1]}, {"options": [0]}]}),
                             ("answer", {"answers": [{"options": [2]}, {"options": [0]}]}),
                             ("answer", {"answers": [{"options": [0]}, {"options": [0]}], "text": "and more"})):
            card = self.host.card("Which tests?")
            self.answered(card, choice, **more)
            eventually(lambda: self.host.doc(card.name)[1] == card.version + 2, 10, "the question again")
        self.assertEqual(claude.model.results(), {})

    def test_questions_with_several_options_and_own_words(self):
        claude = self.claude([[tool("AskUserQuestion", questions=ASKS)], [tool("AskUserQuestion", questions=ASKS)],
                              [tool("AskUserQuestion", questions=ASKS[:1])]])
        card = self.host.card("Which tests?")
        self.assertEqual((card.question["kind"], card.keys()), ("question", ["answer", "stop", "tell", "release"]))
        self.assertEqual([a["multi"] for a in card.question["asks"]], [False, True])
        self.answered(card, "answer", answers=[{"options": [1]}, {"options": [1, 0]}])
        said = claude.result("toolu_main_0_0")
        self.assertIn('"どちらの方式にしますか？"="Postgres"', said)
        self.assertIn('unit, "e2e, slow"', said.replace("\\", ""))
        self.assertEqual(self.outcome(card), "applied")
        card = eventually(lambda: next((c for c in self.host.slots() if c.id != card.id), None), 20, "the second card")
        self.answered(card, "answer", answers=[{"text": "DuckDBで"}, {"options": [0], "text": "only core"}])
        said = claude.result("toolu_main_1_0")
        self.assertIn('="DuckDBで"', said)
        self.assertIn('="unit, only core"', said)
        self.assertEqual(self.outcome(card), "applied")
        card = eventually(lambda: next((c for c in self.host.slots() if len(c.question["asks"]) == 1), None), 20, "the third card")
        self.answered(card, "tell", text="後で決めます")
        self.assertIn("後で決めます", claude.result("toolu_main_2_0"))

    def planning(self, more, before=()):
        return self.claude([*before, [tool("EnterPlanMode")], plan("# 移行の計画\n\n1. do it"), [tool("ExitPlanMode")], *more])

    def test_a_plan_is_sent_back_and_then_approved(self):
        write = tool("Write", file_path=str(self.work / "n"), content="n\n")
        claude = self.planning([[tool("ExitPlanMode")], [write]])
        card = self.host.card("移行の計画")
        self.assertEqual((card.question["kind"], card.keys()), ("plan", ["plan-each", *(["plan-edits"] if self.lasts(card) else []), "tell", "release"]))
        self.assertIn("1. do it", card.question["body"])
        self.assertIn("auto mode", " ".join(one["label"] for one in card.shown["terminal_only"]))
        self.answered(card, "tell", text="手順に戻し方も")
        self.assertIn("手順に戻し方も", claude.result("toolu_main_2_0"))
        self.assertEqual(self.outcome(card), "applied")
        again = self.host.card("移行の計画")
        self.assertNotEqual(again.id, card.id)
        self.answered(again, "plan-each")
        self.assertIn("approved your plan", claude.result("toolu_main_3_0"))
        self.assertEqual(self.outcome(again), "applied")
        self.answered(self.host.card(str(self.work / "n")), "allow")  # Edits are still asked about.
        claude.result("toolu_main_4_0")
        self.assertTrue((self.work / "n").exists())

    def test_manual_approval_ends_an_earlier_accept_edits_mode(self):
        files = [tool("Write", file_path=str(self.work / name), content="n\n") for name in "ab"]
        claude = self.planning([[files[1]]], before=[[files[0]]])
        card = self.host.card(str(self.work / "a"))
        if not self.lasts(card):
            self.skipTest("this version is offered no lasting permission")
        self.answered(card, "always")
        self.answered(self.host.card("移行の計画"), "plan-each")
        self.assertEqual(self.host.card(str(self.work / "b")).question["title"], "Write a file")
        self.assertFalse((self.work / "b").exists())
        self.assertIsNotNone(claude)

    def test_a_plan_edited_meanwhile_is_a_new_question(self):
        claude = self.planning([[say("ok")]])
        card = self.host.card("1. do it")
        path = next((self.host.home / ".claude/plans").iterdir())
        path.write_text("# 移行の計画\n\n1. drop the database")
        again = self.host.card("drop the database")
        self.assertNotEqual(again.id, card.id)
        self.assertEqual(self.state(card, "superseded")["why"], "gone")
        self.conflicts(card, "plan-each")
        self.answered(again, "plan-each")
        said = claude.result("toolu_main_2_0")
        self.assertIn("drop the database", said)
        self.assertNotIn("1. do it", said)

    def test_release_leaves_the_dialog(self):
        claude = self.claude([[bash("touch one")]])
        card = self.host.card("touch one")
        self.answered(card, "release")
        self.assertEqual(self.state(card, "applied")["choice"], "release")
        time.sleep(0.5)
        self.assertIn("Do you want to proceed?", claude.screen())
        claude.keys("1")
        claude.result("toolu_main_0_0")
        self.assertTrue((self.work / "one").exists())

    def test_a_killed_agent_and_a_killed_keeper_leave_no_open_card(self):
        self.claude([[bash("touch one")]], name="c1")
        card = self.host.card("touch one")
        self.host.hc("kill", "c1")
        self.assertEqual(self.state(card, "superseded")["why"], "gone")
        eventually(lambda: not self.host.helpers(), 10, "the helper to end")
        self.claude([[bash("touch two")]], name="c2")
        self.host.card("touch two")
        for pid in self.host.helpers():
            os.kill(pid, signal.SIGKILL)
        self.claude([[bash("touch three")]], name="c3")
        self.host.card("touch three")
        self.assertNotIn("touch two", json.dumps(self.host.slots(None), default=lambda card: card.text))

    def test_a_restarted_core_keeps_the_question_answerable(self):
        claude = self.claude([[bash("touch one")]])
        card = self.host.card("touch one")
        self.host.hc("server", "restart")
        self.host.reconnect()
        again = self.host.card("touch one")
        self.assertEqual(again.id, card.id)
        self.answered(again, "allow")
        claude.result("toolu_main_0_0")
        self.assertTrue((self.work / "one").exists())

    def test_a_stopped_core_is_not_started_again(self):
        claude = self.claude([[bash("touch one")]], session="space-7")
        self.host.card("touch one")
        self.host.hc("server", "stop")
        time.sleep(3)
        self.assertFalse((self.host.run_dir / "herdr-core/default.sock").exists())
        self.assertIn("Do you want to proceed?", claude.screen())
        self.host.hc("server", "start")
        self.host.reconnect()
        self.answered(self.host.card("touch one"), "allow")
        claude.result("toolu_main_0_0")
        self.assertTrue((self.work / "one").exists())

    def test_an_agent_in_a_space_uses_the_default_session(self):
        claude = self.claude([[bash("touch one")]], session="space-7")
        card = self.host.card("touch one")
        self.assertEqual((card.shown["session"], card.shown["terminal"]), ("space-7", claude.terminal))
        self.assertTrue(card.question["terminal_text"], "read from the space's own screen")
        self.answered(card, "allow")
        claude.result("toolu_main_0_0")
        self.assertTrue((self.work / "one").exists())

    def test_print_mode_waits_for_nobody(self):
        claude = self.claude([[bash("touch one")]], args=["-p"])
        claude.result("toolu_main_0_0", seconds=15)
        self.assertEqual(self.host.slots(None), [])
        self.assertFalse((self.work / "one").exists())
