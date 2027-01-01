"""Real Codex and its app-server daemon in a real herdr-core, with `yebisu-ask watch` as the deck's side.

The model is one that calls its tools from a script, as Codex's current models do."""

import json
import os
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

from harness import Codex, LiveCase, codex_binary, eventually  # noqa: E402

PATCH = ("*** Begin Patch\n*** Update File: a.py\n@@\n print(1)\n-print(2)\n+print(3)\n"
         "*** Add File: 新しい.py\n+@@ -1 +1 @@\n*** Delete File: old.py\n*** End Patch")
NOTES = f"""[mcp_servers.notes]
command = "{sys.executable}"
args = ["{Path(__file__).resolve().parent / 'mcp_server.py'}"]
"""


def script(identity, *lines):
    """A turn in which the model runs a script; each line is a tool call whose result it prints."""
    body = "\n".join(f"try {{ text(JSON.stringify(await {line})); }} catch (e) {{ text('caught ' + e); }}" for line in lines)
    return [{"type": "custom_tool_call", "name": "exec", "call_id": identity, "input": body}]


def run(command, why="Why?", **more):
    return f"tools.exec_command({json.dumps(dict(cmd=command, sandbox_permissions='require_escalated', justification=why, **more))})"


def say(text):
    return {"type": "message", "role": "assistant", "id": "said", "content": [{"type": "output_text", "text": text}]}


class Codexes(LiveCase):
    def setUp(self):
        super().setUp()
        if not codex_binary():
            self.skipTest("no codex; set YEBISU_CODEX_TEST_BINARY")

    def codex(self, turns, watch=True, **more):
        if watch:
            self.host.watch()
        return self.agent(Codex, turns, **more)

    def test_each_choice_on_a_command(self):
        codex = self.codex([[say("I will touch it."), *script("c1", run("touch one", "作りますか？"))], script("c2", run("touch two")),
                            script("c3", run("touch three")), script("c4", run("touch four"))])
        card = self.host.card("touch one")
        shown, asked = card.shown, card.question
        self.assertEqual((shown["agent"], shown["terminal"], shown["hold_until_ms"], shown["session_cwd"]), ("codex", None, None, str(self.work)))
        self.assertEqual((asked["command"], asked["agent_note"], asked["title"], asked["context"]),
                         ("touch one", "作りますか？", "Run a command", "I will touch it."))
        self.assertIn("May run outside", asked["grants"][0])
        self.assertEqual(card.keys(), ["accept", "decline", "cancel", "tell"])
        self.assertEqual([one["label"] for one in shown["terminal_only"]],
                         ["Yes, and don't ask again for commands that start with `touch one`"])
        codex.shows("Would you like to run the following command?")
        self.assertFalse((self.work / "one").exists())
        self.answered(card, "accept")
        self.assertEqual(self.outcome(card), "applied")
        card = self.host.card("touch two")
        self.answered(card, "decline")
        self.assertEqual(self.outcome(card), "applied")
        card = self.host.card("touch three")
        self.answered(card, "tell", text="makeを使って")
        self.assertEqual(self.outcome(card), "applied")
        card = self.host.card("touch four")
        heard = json.dumps(codex.model.requests[-1]["request"]["input"], ensure_ascii=False)
        self.assertIn("makeを使って", heard)
        self.assertIn("About the command `touch three`", heard)
        before = len([r for r in codex.model.requests if r["script"] == "main"])
        self.answered(card, "cancel")
        self.assertEqual(self.outcome(card), "applied")
        time.sleep(2)
        self.assertEqual(len([r for r in codex.model.requests if r["script"] == "main"]), before, "the turn must stop")
        self.assertEqual(self.made(), ["one"])

    def test_changes_are_shown_file_by_file(self):
        (self.work / "a.py").write_text("print(1)\nprint(2)\n")
        (self.work / "old.py").write_text("gone\n")
        self.codex([script("c1", f"tools.apply_patch({json.dumps(PATCH)})")])
        card = self.host.card("新しい.py")
        files = {Path(f["path"]).name: (f["change"], [line for hunk in f["hunks"] for line in hunk["lines"]]) for f in card.question["files"]}
        self.assertEqual(files, {"a.py": ("edit", [[" ", "print(1)"], ["-", "print(2)"], ["+", "print(3)"]]),
                                 "新しい.py": ("add", [["+", "@@ -1 +1 @@"]]), "old.py": ("delete", [["-", "gone"]])})
        self.assertEqual(card.question["warnings"], [])
        self.answered(card, "accept")
        self.assertEqual(self.outcome(card), "applied")
        self.assertEqual((self.work / "a.py").read_text(), "print(1)\nprint(3)\n")
        self.assertFalse((self.work / "old.py").exists())

    def test_answered_in_the_terminal_and_watch_started_late(self):
        """The question waits before the watch begins. A second one is up when the first is answered at the terminal."""
        codex = self.codex([script("c1", run("touch one", workdir="/tmp")), script("c2", run("touch two"))], watch=False)
        codex.shows("Would you like to run the following command?")
        self.host.watch()
        first = self.host.card("touch one")
        self.assertEqual((first.shown["cwd"], [w["code"] for w in first.question["warnings"]]), ("/tmp", ["other_directory"]))
        codex.keys("esc")
        self.assertEqual(self.state(first, "superseded")["why"], "terminal")
        self.conflicts(first, "accept")
        self.assertEqual((self.host.slots(), Path("/tmp/one").exists()), ([], False))

    def test_nothing_goes_on_while_a_question_waits(self):
        codex = self.codex([script("c1", run("touch one"))])
        card = self.host.card("touch one")
        calls = len(codex.model.requests)
        time.sleep(40)
        self.assertEqual(len(codex.model.requests), calls, "the model must not be called before the answer")
        self.assertEqual(self.host.doc(card.name), (card.value, card.version))
        self.answered(card, "accept")
        self.assertEqual(self.outcome(card), "applied")
        self.assertEqual(self.made(), ["one"])

    def test_an_answer_written_after_the_terminal_decided_is_not_given(self):
        codex = self.codex([script("c1", run("touch one")), script("c2", run("touch two"))])
        first = self.host.card("touch one")
        codex.shows("Would you like to run the following command?")
        watch = self.host.watchers()[0]
        os.kill(watch, 19)
        codex.keys("y")
        eventually(lambda: (self.work / "one").exists(), 20, "the terminal's yes")
        self.answered(first, "tell", text="too late")
        eventually(lambda: "touch two" in codex.screen(), 20, "the second question")
        os.kill(watch, 18)
        self.state(first, "superseded")
        second = self.host.card("touch two")
        time.sleep(1.5)
        self.assertEqual(self.host.doc(second.name)[0]["state"], "open")
        self.assertNotIn("too late", json.dumps([r["request"].get("input") for r in codex.model.requests]))
        self.answered(second, "decline")
        self.assertEqual(self.outcome(second), "applied")
        self.assertEqual(self.made(), ["one"])

    def test_two_requests_at_once_and_an_old_version(self):
        both = f"Promise.all([{run('touch one')}, {run('touch two')}].map(p => p.catch(e => 'caught ' + e)))"
        self.codex([script("c1", both)])
        one, two = self.host.card("touch one"), self.host.card("touch two")
        self.answered(two, "decline")
        old = two.shown["agent_version"].startswith("0.165.")  # It never completes the refused item then.
        self.state(two, "received" if old else "applied")
        self.assertEqual(self.host.doc(one.name)[0]["state"], "open")
        self.conflicts(two, "accept")
        self.answered(one, "accept")
        self.assertEqual(self.outcome(one), "applied")
        self.assertEqual(self.host.doc(two.name)[0]["state"], "received" if old else "applied")
        self.assertEqual(self.made(), ["one"])

    def test_a_restarted_daemon_or_watch(self):
        codex = self.codex([script("c1", run("touch one"))])
        card = self.host.card("touch one")
        os.kill(self.host.watchers()[0], 9)
        self.host.watch()
        again = self.host.card("touch one")
        self.assertEqual(again.id, card.id, "the same daemon and request")
        daemon = [pid for pid in self.host.helpers(b"app-server\0--listen")]
        for pid in daemon:
            os.kill(pid, 9)
        eventually(lambda: not self.host.slots(), 20, "the questions of a dead daemon to end")
        self.conflicts(again, "accept")
        self.assertEqual(self.made(), [])
        self.assertIsNotNone(codex)

    def test_a_closed_terminal(self):
        """herdr-core ends whatever a terminal started, and the first Codex terminal started the daemon of them all."""
        first = self.codex([[say("ready")]], prompt="")
        eventually(lambda: self.host.helpers(b"app-server\0--listen"), 30, "the daemon")
        first.shows("Ask Codex to do anything")
        self.agent(Codex, [script("c1", run("touch one")), script("c2", run("touch two"))], name="x2")
        card = self.host.card("touch one")
        self.host.hc("kill", "x2")
        time.sleep(3)
        self.assertEqual(self.host.doc(card.name)[0]["state"], "open", "its own terminal is closed")
        self.answered(card, "accept")
        self.assertEqual(self.outcome(card), "applied")
        self.assertEqual(self.made(), ["one"])
        card = self.host.card("touch two")
        self.host.hc("kill", "x1")
        self.state(card, "superseded")
        self.assertEqual(self.made(), ["one"])

    def test_the_watch_outlives_the_terminal_it_was_started_in(self):
        """herdr-core ends whatever carries the mark of a terminal together with that terminal."""
        self.host.start("t", ["sh", "-c", f"{self.host.program} watch --detach; sleep 60"])
        eventually(lambda: [pid for pid in self.host.watchers() if b"HC_SCOPE" not in Path(f"/proc/{pid}/environ").read_bytes()], 20, "a watch")
        time.sleep(1)
        before = self.host.watchers()
        self.host.hc("kill", "t")
        time.sleep(3)
        self.assertEqual(self.host.watchers(), before)

    def test_questions_tools_and_forms(self):
        ask = {"questions": [{"id": "db", "header": "Database", "question": "Which database?", "options": [
            {"label": "Postgres (Recommended)", "description": "Matches prod"}, {"label": "SQLite", "description": "Simple"}]}]}
        question = {"type": "function_call", "name": "request_user_input", "arguments": json.dumps(ask)}
        codex = self.codex(
            [script("c1", 'tools.mcp__notes__add_note({text: "hi"})'), script("c2", 'tools.mcp__notes__add_note({text: "ho"})'),
             script("c3", "tools.mcp__notes__ask({})"), [dict(question, call_id="q1")], [dict(question, call_id="q2")]],
            more_config=NOTES + "[features]\ndefault_mode_request_user_input = true\n")
        card = self.host.card(" of notes")
        self.assertIn("add_note", card.question["title"] + card.question["agent_note"])  # 0.165.0 names it only in the message.
        self.assertEqual((json.loads(card.question["body"]), card.keys()), ({"text": "hi"}, ["accept", "decline"]))
        self.assertEqual([one["label"] for one in card.shown["terminal_only"]], ["Allow for this session", "Always allow"])
        self.answered(card, "accept")
        self.assertIn("NOTED", codex.result("c1"))
        card = self.host.card('\\"ho\\"')
        self.answered(card, "decline")
        self.assertIn("rejected", codex.result("c2"))
        card = self.host.card("Where to deploy?")
        self.assertEqual([[o["label"] for o in a["options"]] for a in card.question["asks"]], [["Staging", "Production"], [], ["Yes", "No"]])
        self.answered(card, "answer", answers=[{"options": [1]}, {"text": "速く"}, {"options": [0]}])
        heard = codex.result("c3").replace("\\", "")
        for part in ('"action": "accept"', '"env": "prod"', '"ok": true'):
            self.assertIn(part, heard)
        card = self.host.card("Which database?")
        self.answered(card, "answer", answers=[{"options": [1]}])
        self.assertIn('"answers":["SQLite"]', codex.result("q1"))
        card = eventually(lambda: next((c for c in self.host.slots() if c.id != card.id), None), 30, "the second question")
        self.answered(card, "answer", answers=[{"text": "DuckDBで"}])
        self.assertIn("DuckDBで", codex.result("q2"))

    def test_a_plan_can_be_read(self):
        codex = self.codex([[say("<proposed_plan>\n# 移行\n1. Do A\n</proposed_plan>")], [say("I began.")]], prompt="")
        codex.shows("Ask Codex to do anything")
        time.sleep(1)

        def planning():  # Codex's list of commands completes what is typed, sometimes twice.
            codex.keys("ctrl+u", *"/plan")
            time.sleep(1)
            codex.keys("enter")
            time.sleep(1)
            return "Plan mode" in codex.screen()

        eventually(planning, 40, lambda: f"plan mode:\n{codex.screen()}")
        self.host.hc("send", "x1", "plan the thing")
        codex.shows("Implement this plan?", 40)
        card = self.host.card("Do A")
        self.assertEqual((card.question["title"], card.keys()), ("Implement this plan?", []))
        codex.keys("1")
        self.state(card, "superseded")

    def test_more_permissions_are_named(self):
        self.codex([script("c1", run("touch one", additional_permissions={"file_system": {"write": [str(self.work)]}})
                           .replace("require_escalated", "with_additional_permissions"))],
                   more_config="[features]\nexec_permission_approvals = true\n")
        card = self.host.card("touch one")
        self.assertTrue(any(str(self.work) in grant and "fileSystem" in grant for grant in card.question["grants"]), card.question["grants"])
        self.answered(card, "accept")
        self.assertEqual(self.outcome(card), "applied")
        self.assertEqual(self.made(), ["one"])

    def test_a_subagent_is_joined_too(self):
        def call(name, identity, **arguments):
            return [{"type": "function_call", "namespace": "collaboration", "name": name, "call_id": identity, "arguments": json.dumps(arguments)}]
        self.codex({"CHILD-TASK": [script("k1", run("touch one", "Child wants this?"))],
                    "main": [call("spawn_agent", "s1", task_name="helper_one", message="CHILD-TASK do it", fork_turns="none"),
                             call("wait_agent", "s2", timeout_ms=60000)]})
        card = self.host.card("Child wants this?")
        self.answered(card, "accept")
        self.assertEqual(self.outcome(card), "applied")
        self.assertEqual(self.made(), ["one"])
