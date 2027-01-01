"""The labels on a dialog, and the decisions they stand for. The screens are recorded from the real CLI."""

import os
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

from support import HOST  # noqa: E402,F401
from yebisu_ask.choices import DECLINE, STOP, TELL, Choices, Refused, dialog, lasting  # noqa: E402
from yebisu_ask.versions import takes_lasting  # noqa: E402

CWD = "/tmp/proj/w"
RULE, THIN = "─" * 100, "╌" * 100
NARROW = f"""
❯ fix it
● Running tests then deploying
  ⎿  $ cd /tmp/some/very/long/path/name/that/wraps && cargo test
{RULE}
 Bash command
 Run tests then deploy
{THIN}
 │ cd /tmp/some/very/long/path/name/that/wraps && cargo test
 │  --workspace --all-features -- --nocapture && ./scripts/deploy.sh
 │  production --region ap-northeast-1
{THIN}
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and allow /tmp/some/very/long/path/name/that access and
      cargo test * and ./scripts/deploy.sh production * commands
   3. Yes, and switch to auto mode · auto mode handles these prompts
      for you
   4. No

 tab to amend · esc to cancel
"""
COMMAND = ("cd /tmp/some/very/long/path/name/that/wraps && cargo test --workspace --all-features -- --nocapture"
           " && ./scripts/deploy.sh production --region ap-northeast-1")
RULES = {"type": "addRules", "behavior": "allow", "destination": "localSettings", "rules": [
    {"toolName": "Read", "ruleContent": "//tmp/some/very/long/path/name/that/**"},
    {"toolName": "Bash", "ruleContent": "cargo test *"},
    {"toolName": "Bash", "ruleContent": "./scripts/deploy.sh production *"}]}
EDITS = {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
FOLDER = {"type": "addDirectories", "directories": ["/tmp"], "destination": "session"}


def rule(tool, content=None, **more):
    entry = {"toolName": tool} if content is None else {"toolName": tool, "ruleContent": content}
    return dict({"type": "addRules", "rules": [entry], "behavior": "allow", "destination": "localSettings"}, **more)


class Dialogs(unittest.TestCase):
    def test_wrapped_labels_of_a_narrow_terminal_are_joined(self):
        text, labels = dialog(NARROW, "Bash", {"command": COMMAND})
        self.assertEqual(labels, [
            (1, "Yes"), (2, "Yes, and allow /tmp/some/very/long/path/name/that access and cargo test * and "
                            "./scripts/deploy.sh production * commands"),
            (3, "Yes, and switch to auto mode · auto mode handles these prompts for you"), (4, "No")])
        self.assertTrue(text.startswith(" Bash command\n Run tests then deploy\n"), text)
        self.assertTrue(text.endswith("esc to cancel"), text)

    def test_the_dialog_of_another_call_is_not_ours(self):
        self.assertIsNone(dialog(NARROW, "Bash", {"command": "touch /tmp/other"}))
        self.assertIsNone(dialog(NARROW, "Write", {"file_path": "/x/other.py"}))
        self.assertIsNone(dialog("$ ls\nfile\n", "Bash", {"command": COMMAND}))

    def test_the_dialog_of_a_call_that_looks_alike_is_not_ours(self):
        """Claude Code runs the hooks of parallel calls together and shows one dialog, `1 of 2`."""
        def screen(shown):
            return f"{'─' * 140}\n Title   1 of 2\n\n   {shown}\n   What it is for\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n"
        long = "/srv/a/very/long/folder/name/that/goes/on/and/on/src/"
        for tool, key, form, one, other in (
                ("Bash", "command", "{}", f"cat {long}alpha", f"cat {long}beta"), ("Bash", "command", "{}", "cat a", "cat ab"),
                ("Bash", "command", "{}", "cat a", "rm x && cat a"), ("Read", "file_path", "Read({})", "/w/a/c.toml", "/w/b/c.toml"),
                ("WebFetch", "url", "url: {}", "https://e.org/api/v2/users", "https://e.org/api/v2/users-delete"),
                ("mcp__t__post", "body", 'tracker - post(body: "{}")', "The same beginning of a long text, then one",
                 "The same beginning of a long text, then two")):
            self.assertIsNotNone(dialog(screen(form.format(one)), tool, {key: one}), one)
            self.assertIsNone(dialog(screen(form.format(other)), tool, {key: one}), one)

    def test_the_dialog_of_another_edit_is_not_ours(self):
        """Edits of files with one name, or of one file, follow each other, and the dialog before may still be up."""
        def screen(path, *lines):
            return "\n".join(["─" * 60, " Edit file", *([" " + path] if path else []), "╌" * 60, *lines, "╌" * 60, " Do you want to make this edit to a.py?",
                              " ❯ 1. Yes", "   2. Yes, allow all edits in p/ during this session (shift+tab)", "   3. No", "", " Esc to cancel"])

        def found(shown, path, *change, tool="Edit"):
            entry = {"hunks": [{"lines": [[mark, text] for mark, text in change]}]}
            return dialog(shown, tool, {"file_path": path}, "/w/here", entry) is not None
        ours = (("-", "x = 1"), ("+", "x = 2  # a long line that wraps"))
        drawn = (" 1   k = 0", " 2 - x = 1", " 2 + x = 2  # a long", "     line that wraps")
        for path, shown in (("/w/p/a.py", "../p/a.py"), ("/w/p/a.py", "/w/p/a.py"), ("/w/here/a.py", "a.py")):
            self.assertTrue(found(screen(shown, *drawn), path, *ours), path)
        self.assertTrue(found(screen("", *drawn), "/w/p/a.py", *ours), "the path is off the screen, the change is not")
        self.assertTrue(found(screen("../p/a.py", "…"), "/w/p/a.py", *ours))
        self.assertTrue(found(screen("../p/a.py", " 1 x = 2"), "/w/p/a.py", ("+", "x = 2"), tool="Write"))
        self.assertFalse(found(screen("../p/a.py", *drawn), "/w/q/a.py", ("-", "x = 1"), ("+", "x = 3")))
        self.assertFalse(found(screen("../p/a.py", *drawn), "/w/p/a.py", ("-", "x = 1"), ("+", "x = 3")))
        self.assertFalse(found(screen("../p/a.py", " 1 x = 2"), "/w/p/a.py", ("+", "x = 3"), tool="Write"))
        self.assertFalse(found(screen("", "…"), "/w/p/a.py", *ours), "nothing shows whose it is")

    def test_a_line_of_an_edit_that_begins_with_a_sign(self):
        """The sign of a change stands right after the number's space. A new file is drawn without signs."""
        def screen(title, *lines):
            return "\n".join(["─" * 60, title, " n.md", "╌" * 60, *lines, "╌" * 60, " Do you want to make this edit to n.md?",
                              " ❯ 1. Yes", "   2. No", "", " Esc to cancel"])

        def found(tool, shown, kind, *change):
            entry = {"change": kind, "hunks": [{"lines": [[mark, text] for mark, text in change]}]}
            return dialog(shown, tool, {"file_path": "/w/n.md"}, "/w", entry) is not None
        edit = screen(" Edit file", " 1  - first", " 2 -- old", " 2 +- new", " 3  + third")
        ours = ((" ", "- first"), ("-", "- old"), ("+", "- new"), (" ", "+ third"))
        self.assertTrue(found("Edit", edit, "edit", *ours))
        self.assertFalse(found("Edit", edit, "edit", *ours[:2], ("+", "- other"), ours[3]))
        made = screen(" Create file", " 1 - first", " 2 + second", " 3 third")
        self.assertTrue(found("Write", made, "add", ("+", "- first"), ("+", "+ second"), ("+", "third")))
        self.assertFalse(found("Write", made, "add", ("+", "- first"), ("+", "second else"), ("+", "third")))

    def test_an_address_is_drawn_percent_encoded(self):
        def screen(shown):
            return f"{'─' * 60}\n Fetch\n\n   url: {shown}\n   prompt: p\n\n Do you want to allow Claude to fetch this content?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n"
        for asked, shown in (("https://e.org/日本/a?q=é b", "https://e.org/%E6%97%A5%E6%9C%AC/a?q=%C3%A9%20b"),
                             ("https://bücher.example/a", "https://xn--bcher-kva.example/a"), ("https://e.org/a%2Fb", "https://e.org/a%2Fb")):
            self.assertIsNotNone(dialog(screen(shown), "WebFetch", {"url": asked}), asked)
        self.assertIsNone(dialog(screen("https://e.org/a%2Fb"), "WebFetch", {"url": "https://e.org/a/b"}))
        self.assertIsNone(dialog(screen("https://e.org/%E6%97%A5/a"), "WebFetch", {"url": "https://e.org/本/a"}))

    def test_a_no_drawn_over_the_hint_of_the_line_above(self):
        """In a narrow terminal some versions leave the end of `(shift+tab)` behind a shorter `No`."""
        def screen(no, hint="(shift+tab)"):
            return f"{'─' * 45}\n Edit file\n a.py\n Do you want to make this edit to a.py?\n ❯ 1. Yes\n   2. Yes, allow all edits during this\n      session {hint}\n   3. {no}\n\n Esc to cancel\n"
        for no in ("No", "Noift+tab)", "Notab)", "No)"):
            found = dialog(screen(no), "Edit", {"file_path": "/w/a.py"}, "/w")
            self.assertEqual(found and found[1][-1], (3, "No"), no)
        for no, hint in (("Nome/dev/work/x", "(shift+tab)"), ("Noift+tab)", ""), ("Nothing", "(shift+tab)")):
            self.assertIsNone(dialog(screen(no, hint), "Edit", {"file_path": "/w/a.py"}, "/w"), no)

    def test_a_second_pane_without_a_frame(self):
        """As 2.1.286 draws it in a wide terminal when it has nothing to show there."""
        beside = {3: "No", 5: "Nothing to diff", 9: "against"}
        lines = ["─" * 60, " Bash command", " cat a", " Do you want to proceed?", " ❯ 1. Yes", "   2. No", "", " Esc to cancel", "", ""]
        shown = "\n".join(f"{line:80}{beside.get(n, '')}".rstrip() for n, line in enumerate(lines))
        text, labels = dialog(shown, "Bash", {"command": "cat a"})
        self.assertEqual((labels, "Nothing" in text), ([(1, "Yes"), (2, "No")], False))

    def test_a_remainder_above_newer_output_is_no_dialog(self):
        shown = f"{'─' * 60}\n cat a\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel · Tab to\n amend\n"
        self.assertIsNotNone(dialog(shown, "Bash", {"command": "cat a"}))
        self.assertIsNone(dialog(shown + "\n● Read a\n\n> \n", "Bash", {"command": "cat a"}))

    def test_a_dialog_already_answered_above_the_prompt_is_not_ours(self):
        self.assertIsNone(dialog(NARROW.replace(" tab to amend · esc to cancel\n", "") + "\n❯ \n ? for shortcuts\n",
                                 "Bash", {"command": COMMAND}))

    def test_a_list_without_numbers_and_with_a_reason(self):
        screen = (f"{RULE}\n Bash command\n One\n{THIN}\n touch /tmp/zz/one2\n{THIN}\n"
                  " Auto mode can't check actions in this session, so this one needs your approval\n\n"
                  " Do you want to proceed?\n ❯ No\n   Yes\n\n tab to amend · esc to cancel\n")
        text, labels = dialog(screen, "Bash", {"command": "touch /tmp/zz/one2"})
        self.assertEqual(labels, [(None, "No"), (None, "Yes")])
        self.assertIn("so this one needs your approval", text)

    def test_a_dialog_in_a_box(self):
        inner = [" Edit file", " a.py", " Do you want to make this edit to a.py?", " ❯ 1. Yes",
                 "   2. Yes, allow all edits during this session (shift+tab)", "   3. No"]
        screen = "╭" + "─" * 60 + "╮\n" + "".join(f"│{line:60}│\n" for line in inner) + "╰" + "─" * 60 + "╯\n Esc to cancel\n"
        _, labels = dialog(screen, "Edit", {"file_path": "/x/a.py"}, "/x")
        self.assertEqual(labels, [(1, "Yes"), (2, "Yes, allow all edits during this session"), (3, "No")])

    def test_dialogs_of_older_versions(self):
        box = "╭" + "─" * 60 + "╮\n│ Create file" + " " * 48 + "│\n╰" + "─" * 60 + "╯\n"
        listed = " ❯ 1. Yes\n   2. Yes, allow all edits during this session (shift+tab)\n   3. No, and tell Claude what to do\n      differently (esc)\n"
        found = dialog(box + " b.py\n Do you want to create b.py?\n" + listed, "Write", {"file_path": "/x/b.py"}, "/x")  # 2.0.45
        self.assertEqual(found[1], [(1, "Yes"), (2, "Yes, allow all edits during this session"),
                                    (3, "No, and tell Claude what to do differently")])
        for after in ("\n> \n", "\n● Done\n", "\n ? for shortcuts\n"):
            self.assertIsNone(dialog(box + " b.py\n Do you want to create b.py?\n" + listed + after, "Write", {"file_path": "/x/b.py"}, "/x"), after)
        screen = f"{RULE}\n Bash command\n\n   npm run a\n   Do it\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Type here to tell Claude what to do differently\n\n Esc to exit\n"
        self.assertEqual(dialog(screen, "Bash", {"command": "npm run a"})[1][1], (2, "Type here to tell Claude what to do differently"))
        screen = (f"   P\n   1. do it\n  {RULE}\n   Claude has written up a plan and is ready to execute. Would you like to proceed?\n\n"  # 2.1.241
                  "   ❯ 1. Yes, and use auto mode\n     2. Yes, manually approve edits\n     3. Tell Claude what to change\n"
                  "        shift+tab to approve with this feedback\n\n   ctrl+g to edit in Vim · ~/.claude/plans/x.md\n")
        self.assertEqual([label for _, label in dialog(screen, "ExitPlanMode", {})[1]],
                         ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"])

    def test_the_question_of_a_long_file_name_may_wrap(self):
        screen = (f"{RULE}\n Edit file\n a_rather_long_name.py\n{THIN}\n Do you want to make this edit to\n a_rather_long_name.py?\n"
                  " ❯ 1. Yes\n   2. No\n esc to cancel\n")
        self.assertEqual(dialog(screen, "Edit", {"file_path": "/x/a_rather_long_name.py"}, "/x")[1], [(1, "Yes"), (2, "No")])


class Lasting(unittest.TestCase):
    def test_labels_seen_in_the_real_dialogs(self):
        for label, tool, *suggestions in (
                (f"Yes, and don't ask again for npm run * and rm -rf old commands in {CWD}", "Bash",
                 dict(rule("Bash"), rules=[{"toolName": "Bash", "ruleContent": c} for c in ("npm run *", "rm -rf old")])),
                (f"Yes, and don't ask again for curl https://example.com/x and sh commands in {CWD}", "Bash",
                 rule("Bash", "curl https://example.com/x"), rule("Bash", "sh")),
                ("Yes, and don’t ask again for: git push *", "Bash", rule("Bash", "git push *")),
                ("Yes, and don't ask again for example.com", "WebFetch", rule("WebFetch", "domain:example.com")),
                ("Yes, allow reading from /etc during this session", "Read", rule("Read", "//etc/**", destination="session")),
                ("Yes, and don't ask again for this tool in this project", "mcp__notes__add", rule("mcp__notes__add")),
                ("Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session",
                 "Write", EDITS),
                ("Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session; "
                 "Yes, and always allow access to /tmp for this session", "Write", EDITS, FOLDER),
                ("Yes, and always allow access to /tmp from this project", "Bash", FOLDER),
                ("Yes, and allow /tmp/some/very/long/path/name/that access and cargo test * and "
                 "./scripts/deploy.sh production * commands", "Bash", RULES)):
            self.assertEqual(lasting(label, tool, suggestions, CWD), suggestions, label)

    def test_only_what_the_label_names_is_granted(self):
        self.assertEqual(lasting("Yes, and always allow access to /tmp from this project", "Bash", [FOLDER, EDITS], CWD), [FOLDER])

    def test_anything_uncertain_stays_in_the_terminal(self):
        for label, *suggestions in (
                ("Yes, and switch to auto mode · auto mode handles these prompts for you", FOLDER, EDITS),
                ("Yes, and always allow access to /tmp from this project; Yes, and switch to auto mode", FOLDER),
                ("Yes, and don't ask again for git push * commands", rule("Bash", "git *")),
                ("Yes, and don't ask again for npm run * and…", rule("Bash", "npm run *")),
                ("Yes, and don't ask again for npm run * in all projects", rule("Bash", "npm run *")),
                ("Yes, and always allow access to /tmp/sub from this project", FOLDER),
                ("Yes, and don't ask again for this tool", rule("Bash")),
                ("Yes, and don't ask again for npm run *", dict(rule("Bash", "npm run *"), behavior="deny")),
                ("Yes, and don't ask again for npm run *",
                 dict(rule("Bash"), rules=[{"toolName": "Bash", "ruleContent": c} for c in ("npm run *", "rm *")])),
                ("Yes, and bypass permissions", {"type": "setMode", "mode": "bypassPermissions", "destination": "session"}),
                ("Yes, and don't ask again",), ("Maybe later",), ("Yes",)):
            self.assertIsNone(lasting(label, "Bash", suggestions, CWD), label)

    def test_a_folder_under_home_may_be_shortened(self):
        update = {"type": "addDirectories", "directories": [os.path.expanduser("~/code")], "destination": "session"}
        self.assertEqual(lasting("Yes, and always allow access to ~/code from this project", "Bash", [update], CWD), [update])


def asked(kind="permission", tool="Bash", **more):
    return dict({"kind": kind, "tool": tool, "truncated": False, "warnings": [], "asks": []}, **more)


class Offers(unittest.TestCase):
    dialog = [(1, "Yes"), (2, "Yes, and don’t ask again for: git push *"),
              (3, "Yes, and switch to auto mode · auto mode handles these prompts for you"), (4, "No")]

    def offer(self, labels=None, question=None, data=None, suggestions=(), helper=False, lasts=True):
        return Choices(question or asked(), data or {}, labels, list(suggestions), CWD, helper, lasts)

    def test_a_version_that_may_run_the_next_question_gets_no_lasting_yes(self):
        found = self.offer(self.dialog, suggestions=[rule("Bash", "git push *")], lasts=False)
        self.assertEqual([c["key"] for c in found.shown], ["allow", "stop", "tell", "release"])
        self.assertEqual([one["n"] for one in found.terminal_only], [2, 3])
        labels = [(1, "Yes, auto-accept edits"), (2, "Yes, manually approve edits"), (3, "No, keep planning")]
        found = self.offer(labels, asked("plan"), {"plan": "# P", "planFilePath": "/p"}, lasts=False)
        self.assertEqual([c["key"] for c in found.shown], ["plan-each", "tell", "release"])
        self.assertEqual(found.terminal_only, [{"n": 1, "label": "Yes, auto-accept edits"}])
        for versions, wanted in ((["2.1.286"], True), (["2.1.358", "", "2.1.300"], True), (["2.1.285"], False), (["2.1.359"], False),
                                 ([], False), (["", ""], False), (["2.1.358", "2.1.241"], False), (["2.1.358-beta"], False), (["x"], False)):
            self.assertEqual(takes_lasting(versions), wanted, versions)

    def test_the_dialog_gives_words_and_numbers(self):
        found = self.offer(self.dialog, suggestions=[rule("Bash", "git push *"), EDITS])
        self.assertEqual([(c["key"], c["n"], c["label"], c["then"], c["style"], c["text"]) for c in found.shown], [
            ("allow", 1, "Yes", "runs", "primary", "none"),
            ("always", 2, "Yes, and don’t ask again for: git push *", "runs", "danger", "none"),
            ("stop", 4, "No", "stops", "default", "none"),
            ("tell", None, "No, and say what to do instead", "goes_on", "default", "required"),
            ("release", None, "Answer in the terminal", "goes_on", "default", "none")])
        self.assertEqual(found.terminal_only, [{"n": 3, "label": self.dialog[2][1]}])
        self.assertEqual(found.shown[1]["grants"], [
            "Bash(git push *) — in this project's own settings on this host (.claude/settings.local.json)"])
        self.assertEqual(found.outputs["always"]["updatedPermissions"], [rule("Bash", "git push *")])

    def test_no_lasting_yes_with_a_warning_and_no_yes_at_all_on_a_cut_card(self):
        warned = self.offer(self.dialog, asked(warnings=[{"code": "other_directory", "path": "/"}]), suggestions=[rule("Bash", "git push *")])
        self.assertEqual([c["key"] for c in warned.shown], ["allow", "stop", "tell", "release"])
        self.assertEqual([one["n"] for one in warned.terminal_only], [2, 3])
        cut = {"truncated": True}
        for kind, left in (("permission", ["stop", "tell", "release"]), ("question", ["stop", "tell", "release"]), ("plan", ["tell", "release"])):
            found = self.offer(question=asked(kind, **cut), data={"plan": "p", "planFilePath": "/p"})
            self.assertEqual([c["key"] for c in found.shown], left)

    def test_a_plan(self):
        labels = [(1, "Yes, and use auto mode"), (2, "Yes, manually approve edits"), (3, "Tell Claude what to change")]
        data = {"plan": "# P", "planFilePath": "/p", "more": 1}
        found = self.offer(labels, asked("plan"), data)
        self.assertEqual([(c["key"], c["n"], c["style"]) for c in found.shown], [
            ("plan-each", 2, "primary"), ("plan-edits", None, "danger"), ("tell", 3, "default"), ("release", None, "default")])
        self.assertEqual(found.terminal_only, [{"n": 1, "label": "Yes, and use auto mode"}])
        for key, mode in (("plan-each", "default"), ("plan-edits", "acceptEdits")):
            self.assertEqual(found.reply({"choice": key}), {
                "behavior": "allow", "updatedInput": {"plan": "# P\n", "planFilePath": "/p", "more": 1},
                "updatedPermissions": [{"type": "setMode", "mode": mode, "destination": "session"}]})
        self.assertEqual([c["key"] for c in self.offer(labels, asked("plan"), {"plan": "# P"}).shown], ["tell", "release"])

    def test_a_subagent_goes_on(self):
        found = self.offer(helper=True)
        self.assertEqual([c["key"] for c in found.shown], ["allow", "decline", "tell", "release"])
        self.assertEqual(found.reply({"choice": "decline"}), {"behavior": "deny", "message": DECLINE})

    def test_outputs_never_interrupt(self):
        found = self.offer()
        self.assertEqual(found.reply({"choice": "allow"}), {"behavior": "allow"})
        self.assertEqual(found.reply({"choice": "stop"}), {"behavior": "deny", "message": STOP})
        for words in ("だめ", "  - name: b\n  - name: c\n"):  # As they were typed.
            self.assertEqual(found.reply({"choice": "tell", "text": words}), {"behavior": "deny", "message": TELL + words})
        self.assertIsNone(found.reply({"choice": "release"}))

    def test_refused(self):
        found = self.offer()
        for answer in (None, {}, "allow", {"choice": "always"}, {"choice": "allow", "text": "but"}, {"choice": "stop", "text": "x"},
                       {"choice": "tell"}, {"choice": "tell", "text": "  "}, {"choice": "tell", "text": 1}, {"choice": "release", "text": "x"}):
            with self.assertRaises(Refused, msg=repr(answer)):
                found.reply(answer)


class Answers(unittest.TestCase):
    questions = [{"question": "Which?", "multiSelect": True, "options": [{"label": "a"}, {"label": "b, c"}, {"label": 'd "e"'}]},
                 {"question": "Why?", "options": [{"label": "x, y"}, {"label": "z", "preview": "shown"}]}]

    def give(self, *answers):
        data = {"questions": self.questions, "metadata": 1}
        output = Choices(asked("question", "AskUserQuestion"), data, None, [], CWD).reply({"choice": "answer", "answers": list(answers)})
        self.assertEqual({k: output["updatedInput"][k] for k in data}, data)
        return output["updatedInput"]["answers"], output["updatedInput"].get("annotations")

    def test_places_become_the_agents_own_labels(self):
        self.assertEqual(self.give({"options": [2, 0, 1]}, {"options": [0]}), (
            {"Which?": 'a, "b, c", "d \\"e\\""', "Why?": "x, y"}, None))
        self.assertEqual(self.give({"options": [0], "text": "自由, に"}, {"options": [1]}), (
            {"Which?": 'a, "自由, に"', "Why?": "z"}, {"Why?": {"preview": "shown"}}))
        self.assertEqual(self.give({"text": "only"}, {"text": "own, words"})[0], {"Which?": "only", "Why?": "own, words"})
        self.assertEqual(self.give({"text": "  a:\n    b"}, {"text": "x"})[0]["Which?"], "  a:\n    b")

    def test_refused(self):
        good = {"options": [0]}
        for answers in ([], [good], [good, {}], [good, None], [good, {"options": [0, 1]}], [good, {"options": [0], "text": "x"}],
                        [good, {"options": [2]}], [good, {"options": [-1]}], [good, {"options": [True]}], [good, {"options": ["x"]}],
                        [{"options": [0, 0]}, good], [good, {"text": 5}], [good, {"options": 0}]):
            with self.assertRaises(Refused, msg=repr(answers)):
                self.give(*answers)
