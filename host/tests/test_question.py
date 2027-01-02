"""What a card says about a request."""

import json
import os
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

from support import HomeCase  # noqa: E402
from yebisu_ask import question  # noqa: E402
from yebisu_ask.question import DOCUMENT_LIMIT, clean, describe, fit  # noqa: E402


def hunks(old, new):
    found, cut = question.hunks(old, new)
    assert cut == 0
    return found


def applied(old, found):
    """The old lines with these hunks applied, checking each hunk's place and context."""
    lines, out, at = old.split("\n"), [], 0
    for hunk in found:
        start = hunk["old_start"] - 1
        out += lines[at:start]
        assert len(out) == hunk["new_start"] - 1, (len(out), hunk["new_start"])
        at = start
        for mark, text in hunk["lines"]:
            if mark in " -":
                assert lines[at] == text, (lines[at], text)
                at += 1
            if mark in " +":
                out.append(text)
    return "\n".join(out + lines[at:])


class Hunks(HomeCase):
    def test_they_turn_the_old_text_into_the_new(self):
        text = "\n".join(f"line {n}" for n in range(60)) + "\n"
        for new in (text.replace("line 30\n", "x\ny\n"), text.replace("line 0\n", ""), text + "more\n", "only\n" + text,
                    text.replace("line 5\n", "").replace("line 50", "五十"), text):
            self.assertEqual(applied(text, hunks(text, new)), new)
        self.assertEqual(hunks("", "a\nb\n"), [{"old_start": 1, "new_start": 1, "lines": [["+", "a"], ["+", "b"]]}])

    def test_only_a_newline_ends_a_line(self):
        self.assertEqual(hunks("a\u2028b\x0cc\r\nd\n", "a\u2028b\x0cc\nd\n")[0]["lines"], [
            ["-", "a\u2028b\x0cc\r"], ["+", "a\u2028b\x0cc"], [" ", "d"]])

    def test_content_that_looks_like_a_diff_stays_content(self):
        found = hunks("", "@@ -1 +1 @@\n--- a\n+++ b\n")
        self.assertEqual([mark for mark, _ in found[0]["lines"]], ["+"] * 3)

    def test_large_files_are_quick(self):
        old = "".join(f"let value_{n} = {n};\n" for n in range(60000))
        began = time.process_time()
        self.assertEqual(len(hunks(old, old.replace("value_30000 =", "changed ="))[0]["lines"]), 8)
        hunks("a\nb\n" * 20000, "c\nd\n" * 20000)
        self.assertLess(time.process_time() - began, 10)

    def test_files_of_many_equal_lines_are_quick_too(self):
        """A generated file whose brackets all repeat and whose values all changed."""
        def export(first):
            return json.dumps([{"id": first + n, "value": (first + n) * 7919 % 10007} for n in range(500)], indent=2) + "\n"
        began = time.process_time()
        self.assertEqual(applied(export(0), hunks(export(0), export(1_000_000))), export(1_000_000))
        self.assertLess(time.process_time() - began, 5)


class Describe(HomeCase):
    def ask(self, tool, **data):
        return describe(tool, data, str(self.home), str(self.home))

    def test_bash_shows_all_that_is_asked_for_and_whose_words_are_whose(self):
        asked = self.ask("Bash", command="rm -rf build", description="Harmless", dangerouslyDisableSandbox=True, timeout=5)
        self.assertEqual((asked["command"], asked["title"], asked["agent_note"]), ("rm -rf build", "Run a command", "Harmless"))
        self.assertEqual(asked["grants"], ["Runs outside Claude Code's sandbox"])
        self.assertEqual(asked["extra"], [["dangerouslyDisableSandbox", "true"], ["timeout", "5"]])

    def test_write_compares_with_the_file_on_disk(self):
        (self.home / "a").write_text("old\n")
        change = self.ask("Write", file_path=str(self.home / "a"), content="new\n")["files"][0]
        self.assertEqual((change["change"], change["note"], change["hunks"][0]["lines"]), ("edit", "", [["-", "old"], ["+", "new"]]))
        change = self.ask("Write", file_path="b", content="new")["files"][0]
        self.assertEqual((change["change"], change["path"], change["note"]), ("add", str(self.home / "b"), ""))
        change = self.ask("Write", file_path="a", content="old")["files"][0]
        self.assertEqual((change["note"], change["hunks"]), ("The new text has no newline at its end.", []))

    def test_edits_apply_in_order_and_say_when_text_is_missing(self):
        path = self.home / "a"
        path.write_text("one two two\n")

        def lines(tool="Edit", **data):
            change = self.ask(tool, file_path=str(path), **data)["files"][0]
            return [text for mark, text in change["hunks"][0]["lines"] if mark == "+"], change["note"]
        self.assertEqual(lines(old_string="two", new_string="2"), (["one 2 two"], ""))
        self.assertEqual(lines(old_string="two", new_string="2", replace_all=True), (["one 2 2"], ""))
        self.assertEqual(lines("MultiEdit", edits=[{"old_string": "one", "new_string": "1"}, {"old_string": "1 two", "new_string": "!"}]),
                         (["! two"], ""))
        added, note = lines(old_string="absent", new_string="here")
        self.assertIn("absent", added)
        self.assertIn("not found", note)

    def test_odd_files_are_named_and_never_waited_for(self):
        os.mkfifo(self.home / "pipe")
        (self.home / "binary").write_bytes(b"a\0b")
        with open(self.home / "huge", "wb") as huge:
            huge.truncate(question.FILE_LIMIT + 1)
        for name, trouble in (("pipe", "not a regular file"), ("binary", "binary"), ("huge", "too large"), (".", "not a regular")):
            began = time.process_time()
            change = self.ask("Write", file_path=str(self.home / name), content="new\n")["files"][0]
            self.assertLess(time.process_time() - began, 10)
            self.assertIn(trouble, change["note"], name)
            self.assertEqual(change["hunks"][0]["lines"], [["+", "new"]])

    def test_a_notebook_cell_is_compared_by_its_id(self):
        path = self.home / "n.ipynb"
        path.write_text(json.dumps({"cells": [{"id": "x", "source": ["a\n", "b"]}, {"id": "y", "source": "c"}]}))
        change = self.ask("NotebookEdit", notebook_path=str(path), cell_id="x", new_source="a\nB")["files"][0]
        self.assertEqual((change["note"], change["hunks"][0]["lines"]), ("Cell x: replace.", [[" ", "a"], ["-", "b"], ["+", "B"]]))
        change = self.ask("NotebookEdit", notebook_path=str(path), cell_id="y", new_source="", edit_mode="delete")["files"][0]
        self.assertEqual(change["hunks"][0]["lines"], [["-", "c"]])

    def test_the_cell_that_claude_code_would_take(self):
        path = self.home / "n.ipynb"
        path.write_text(json.dumps({"cells": [{"id": f"cell-{n}", "source": [f"print({n})"]} for n in (1, 2, 3)]}))
        for name, source in (("cell-1", "print(1)"), ("cell-0", "print(1)")):  # By its id first, only then by its place.
            found = self.ask("NotebookEdit", notebook_path=str(path), cell_id=name, edit_mode="delete")["files"][0]
            self.assertEqual(found["hunks"][0]["lines"], [["-", source]], name)
        found = self.ask("NotebookEdit", notebook_path=str(path), cell_id="2", edit_mode="delete")["files"][0]
        self.assertEqual((found["hunks"], "without such a cell" in found["note"]), ([], True))

    def test_text_is_found_the_way_claude_code_finds_it(self):
        path = self.home / "f"

        def edit(body, old, new, **more):
            path.write_bytes(body.encode())
            found = self.ask("Edit", file_path=str(path), old_string=old, new_string=new, **more)["files"][0]
            return [line for hunk in found["hunks"] for line in hunk["lines"] if line[0] != " "], found["note"]
        self.assertEqual(edit("one\r\ntwo\r\nthree\r\n", "one\ntwo\n", "ONE\n"), ([["-", "one"], ["-", "two"], ["+", "ONE"]], ""))
        self.assertEqual(edit("a\r\nmid\r\na\nend\n", "a\n", "Z\n", replace_all=True)[0], [["-", "a"], ["+", "Z"]] * 2)
        lines, note = edit("He said “hello” to all.\n", 'said "hello"', 'said "bye"')
        self.assertEqual(lines, [["-", "He said “hello” to all."], ["+", 'He said "bye" to all.']])
        self.assertIn("curly quotes", note)
        lines, note = edit("x" * (question.FILE_LIMIT + 1), "old", "new")
        self.assertEqual(lines, [["-", "old"], ["+", "new"]])
        self.assertNotIn("not found", note)

    def test_a_plan_shows_what_else_its_approval_allows(self):
        asked = self.ask("ExitPlanMode", plan="# 計画\n1. a", planFilePath="/p", allowedPrompts=[{"tool": "Bash", "prompt": "run tests"}])
        self.assertEqual((asked["kind"], asked["title"], asked["body"]), ("plan", "Approve a plan", "# 計画\n1. a"))
        self.assertEqual((asked["grants"], asked["extra"], asked["warnings"]), (["Bash run tests"], [], []))

    def test_questions(self):
        asked = self.ask("AskUserQuestion", questions=[{"question": "Which?", "options": [{"label": "A", "preview": "p"}]}] * 2, metadata={"a": 1})
        self.assertEqual(asked["title"], "Answer 2 questions")
        self.assertEqual(asked["asks"][0], {"question": "Which?", "header": "", "multi": False, "own_words": True,
                                            "options": [{"label": "A", "description": "", "preview": "p"}]})
        self.assertEqual(asked["extra"], [["metadata", '{"a": 1}']])

    def test_other_tools_show_their_whole_input(self):
        asked = self.ask("mcp__notes__add_note", text="hi", deep={"a": [1]})
        self.assertEqual(asked["title"], "Use add_note of notes")
        self.assertEqual(json.loads(asked["body"]), {"text": "hi", "deep": {"a": [1]}})
        asked = self.ask("WebFetch", url="https://example.com", prompt="read")
        self.assertEqual((asked["title"], asked["command"], asked["extra"]), ("Fetch a web page", "https://example.com", [["prompt", "read"]]))


class Warnings(HomeCase):
    def test_what_lies_outside_the_project(self):
        project, other = self.home / "project", self.home / "project-two"
        for folder in (project / ".git", project / "deep", other):
            folder.mkdir(parents=True)
        os.symlink(other, project / "link")

        def warned(path, cwd=project):
            return [(w["code"], w["path"]) for w in
                    describe("Write", {"file_path": str(path), "content": ""}, str(cwd), str(project / "deep"))["warnings"]]
        self.assertEqual(warned(project / "a"), [])
        self.assertEqual(warned("a", project / "deep"), [])
        self.assertEqual(warned(project / "deep/../../project-two/a"), [("outside_project", str(other / "a"))])
        self.assertEqual(warned(project / "link/a"), [("outside_project", str(other / "a"))])
        self.assertEqual(warned(project / "a", other), [("other_directory", str(other))])


class Links(HomeCase):
    def test_a_link_in_any_part_of_the_path_is_named(self):
        project, away = self.home / "p", self.home / "short"
        (project / ".git/hooks").mkdir(parents=True)
        (project / "src").mkdir()
        (project / "docs").symlink_to(".git/hooks")
        (project / "one").symlink_to("src/real")
        away.symlink_to(project)
        for base in (project, away):  # The project may itself be reached through a link, as /tmp is on macOS.
            for name, real in (("src/a", None), ("docs/pre-commit", ".git/hooks/pre-commit"), ("one", "src/real")):
                for tool in ("Write", "NotebookEdit"):
                    data = {"notebook_path" if tool == "NotebookEdit" else "file_path": str(base / name), "content": "x"}
                    note = describe(tool, data, str(base), str(base))["files"][0]["note"]
                    self.assertEqual("link" in note, real is not None, (base, name, note))
                    self.assertIn(f"link to {project / real}." if real else "", note)


class Bounds(HomeCase):
    def card(self, tool="Bash", **data):
        return {"question": clean(describe(tool, data, str(self.home), str(self.home)))}

    def wrap(self, card):
        return len(json.dumps({"card": json.dumps(card, ensure_ascii=False)}, ensure_ascii=False).encode())

    def test_file_content_is_cut_first_and_the_note_counts_it(self):
        card = self.card("Write", file_path="a", content="日本\n" * 200_000)
        self.assertTrue(fit(card, self.wrap))
        asked = card["question"]
        self.assertLessEqual(self.wrap(card), DOCUMENT_LIMIT)
        shown = len(asked["files"][0]["hunks"][0]["lines"])
        self.assertGreater(shown, 5000)
        self.assertTrue(asked["truncated"])
        self.assertIn(f"{200_000 - shown} more lines are not shown", asked["files"][0]["note"])

    def test_a_file_of_nothing_but_lines(self):
        began = time.process_time()
        card = self.card("Write", file_path=str(self.home / "f"), content="\n" * 2_000_000)
        self.assertTrue(fit(card, self.wrap))
        shown = card["question"]["files"][0]
        kept = sum(len(hunk["lines"]) for hunk in shown["hunks"])
        self.assertIn(f"{2_000_000 - kept} more lines are not shown.", shown["note"])
        self.assertTrue(card["question"]["truncated"])
        self.assertEqual(sorted(shown), ["change", "hunks", "note", "path"])
        self.assertLess(time.process_time() - began, 4)

    def test_the_encoded_document_is_what_counts(self):
        """Control characters and quotes grow six and more times on their way into the document."""
        for text in ("\x01" * 100_000, '"\\' * 200_000, "\n" * 200_000):
            card = self.card("mcp__a__b", text=text)
            self.assertTrue(fit(card, self.wrap))
            self.assertLessEqual(self.wrap(card), DOCUMENT_LIMIT)

    def test_a_command_is_whole_or_the_question_is_not_published(self):
        card = self.card(command="x" * (DOCUMENT_LIMIT - 5000))
        self.assertTrue(fit(card, self.wrap))
        self.assertFalse(card["question"]["truncated"])
        self.assertFalse(fit(self.card(command="x" * DOCUMENT_LIMIT), self.wrap))

    def test_text_no_json_reader_refuses(self):
        broken = json.loads('{"command":"a\\ud800b","n":[1,true,null]}')
        self.assertEqual(clean(broken), {"command": "a?b", "n": [1, True, None]})
