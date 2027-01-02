"""Real Claude Code where its record, its dialog or its hook does not look the ordinary way."""

import json
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

from harness import Claude, LiveCase, bash, eventually, say, tool  # noqa: E402

WORKFLOW = """export const meta = { name: 'probe', description: 'probe one agent' }
const r = await agent('ALPHA-TASK do it')
return r
"""


class Edges(LiveCase):
    def setUp(self):
        super().setUp()
        self.host.helper("install")
        self.assertFalse(list((self.host.home / ".claude").rglob("*.jsonl")), "looking whether the hook runs leaves no session behind")

    def claude(self, turns, **more):
        return self.agent(Claude, turns if isinstance(turns, dict) else {"main": turns}, **more)

    def test_a_subagents_question_waits_for_the_owner(self):
        self.claude({"main": [[tool("Agent", description="Alpha", prompt="ALPHA-TASK", subagent_type="general-purpose")]],
                     "ALPHA-TASK": [[bash("touch one")]]})
        card = self.host.card("touch one")
        self.assertTrue(card.shown["dialog_hidden"])
        time.sleep(20)
        self.assertEqual(self.host.doc(card.name), (card.value, card.version))
        self.answered(card, "allow")
        self.assertEqual(self.outcome(card), "applied")
        self.assertEqual(self.made(), ["one"])

    def test_an_agent_of_a_workflow_is_not_the_main_agent(self):
        claude = self.claude({"main": [[tool("Workflow", script=WORKFLOW)], [bash("sleep 6")], [say("main speaks"), bash("touch one; sleep 1")]],
                              "ALPHA-TASK": [[say("alpha speaks"), bash("touch one; sleep 1")]]})
        self.answered(self.host.card("Workflow"), "allow")
        own = self.host.card("touch one")
        self.assertEqual((own.shown["dialog_hidden"], own.question["context"]), (True, "alpha speaks"))
        main = eventually(lambda: next((c for c in self.host.slots() if "touch one" in c.text and c.id != own.id), None), 40, claude.screen)
        self.answered(main, "allow")
        self.state(main, "applied")
        time.sleep(3)
        self.assertEqual(self.host.doc(own.name)[0]["state"], "open", "another agent's decision is not this one's")
        self.answered(own, "allow")
        self.assertEqual(self.outcome(own), "applied")

    def test_a_question_asked_while_the_core_is_down(self):
        """Here the helper finds no program to start one with, as after an update that went wrong."""
        self.host.hc("server", "stop")
        claude = self.claude([[bash("touch one")]], session="space-7", env={"PATH": "/usr/local/bin:/usr/bin:/bin"})
        claude.shows("Do you want to proceed?")
        time.sleep(1.5)
        self.host.hc("server", "start")
        self.host.reconnect()
        card = self.host.card("touch one")
        self.assertEqual((card.shown["session"], card.shown["terminal"]), ("space-7", claude.terminal))
        self.assertIn(("allow", 1), [(c["key"], c["n"]) for c in card.choices])
        self.answered(card, "allow")
        self.assertEqual(self.outcome(card), "applied")

    def test_edits_of_files_with_one_name(self):
        """Each card has the labels of its own dialog, also right after the one before was answered."""
        calls, paths = [], [self.host.dir / name / "a.py" for name in ("p", "q")]
        for path in paths:
            path.parent.mkdir()
            path.write_text("one = 1\ntwo = 2\n")
        for old, new in (("one = 1", "one = 3"), ("two = 2", "two = 4")):
            calls.append([tool("Edit", file_path=str(path), old_string=old, new_string=new) for path in paths])
        claude = self.claude([[tool("Read", file_path=str(path))] for path in paths] + calls)
        for path in paths:
            self.answered(self.host.card(str(path)), "allow")
        for number in range(4):
            path = paths[number % 2]
            card = self.host.card(str(path))
            self.assertIn(f"{path.parent.name}/a.py", card.question["terminal_text"])
            self.assertIn(calls[number // 2][0]["input"]["new_string"], card.question["terminal_text"])
            lasting = [one["label"] for one in card.choices + card.shown["terminal_only"] if one["label"].startswith("Yes, ")]
            self.assertTrue(lasting, card.question["terminal_text"])
            self.assertFalse([one for one in lasting if f" {paths[1 - number % 2].parent.name}/" in one])
            self.answered(card, "allow")
            self.assertEqual(self.outcome(card), "applied")
        claude.result("toolu_main_3_1")

    def test_a_card_never_shows_the_dialog_of_another_call(self):
        """Claude Code runs the hooks of parallel reads together, but shows one dialog at a time."""
        for name in ("a", "b"):
            (self.host.dir / name).mkdir()
            (self.host.dir / name / "config.toml").write_text("x\n")
        self.claude([[tool("Read", file_path=str(self.host.dir / name / "config.toml")) for name in ("a", "b")]])
        eventually(lambda: len(self.host.slots()) == 2, 30, "two cards")
        for card in self.host.slots():
            other = "/b/" if "/a/" in card.question["command"] else "/a/"
            self.assertNotIn(f"{other}config.toml", card.question["terminal_text"])
            self.assertNotIn(f"{other}", json.dumps(card.shown["terminal_only"]) + "/")

    def test_the_cell_on_the_card_is_the_cell_that_goes(self):
        book, cells = self.work / "n.ipynb", [
            {"cell_type": "code", "id": f"cell-{n}", "metadata": {}, "outputs": [], "execution_count": None, "source": [f"print({n})"]} for n in (1, 2, 3)]
        book.write_text(json.dumps({"cells": cells, "metadata": {}, "nbformat": 4, "nbformat_minor": 5}))
        claude = self.claude([[tool("Read", file_path=str(book))],
                              [tool("NotebookEdit", notebook_path=str(book), cell_id="cell-1", new_source="", edit_mode="delete")]])
        card = self.host.card("cell-1")
        self.assertEqual(card.question["files"][0]["hunks"][0]["lines"], [["-", "print(1)"]])
        self.answered(card, "allow")
        claude.result("toolu_main_1_0")
        self.assertEqual([cell["id"] for cell in json.loads(book.read_text())["cells"]], ["cell-2", "cell-3"])

    def test_decided_in_the_terminal_although_the_input_reads_differently(self):
        """A relative path, which the hook gets absolute, and a command that another hook rewrote."""
        rewrite = self.host.dir / "rewrite.py"
        rewrite.write_text("import json,sys\nasked = json.load(sys.stdin)['tool_input']\n"
                           "asked['command'] = 'true; ' + asked['command']\nprint(json.dumps({'hookSpecificOutput': "
                           "{'hookEventName': 'PreToolUse', 'permissionDecision': 'ask', 'updatedInput': asked}}))\n")
        hooks = {"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": f"python3 -I {rewrite}"}]}]}}
        claude = self.claude([[tool("Write", file_path="rel.txt", content="x\n")], [bash("touch two")]], args=["--settings", json.dumps(hooks)])
        for name in ("rel.txt", "true; touch two"):
            card = self.host.card(name)
            claude.shows("Do you want")
            claude.keys("1")
            self.assertEqual(self.state(card, "superseded")["why"], "terminal", name)

    def test_an_answer_that_claude_code_drops_comes_back(self):
        """A tool that needs a person takes no Yes from a hook. Its dialog then still stands."""
        config = self.host.dir / "mcp.json"
        server = str(Path(__file__).with_name("mcp_server.py"))
        config.write_text(json.dumps({"mcpServers": {"notes": {"command": sys.executable, "args": [server]}}}))
        claude = self.claude([[tool("mcp__notes__sign", text="hello there")]], args=["--mcp-config", str(config)], prompt=None)
        claude.shows("? for shortcuts", 20)
        time.sleep(3)
        self.host.hc("send", "c1", "fix it")
        card = self.host.card("mcp__notes__sign")
        self.answered(card, "allow")
        self.state(card, "received")
        settled = self.state(card, "superseded", "applied")
        if settled["state"] == "applied":  # Older versions take it.
            self.assertIn("NOTED", claude.result("toolu_main_0_0"))
        else:
            self.assertEqual((settled["why"], claude.model.results()), ("unused", {}))
