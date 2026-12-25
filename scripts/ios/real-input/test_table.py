from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import callbacks  # noqa: E402
import received  # noqa: E402
import table  # noqa: E402
import test_build  # noqa: E402

OLD = "2c5fd08a6ec8377a5bb90d7a7749b7a05616e250"


class ReceivedTest(unittest.TestCase):
    def test_bytes_become_what_was_typed(self):
        for pieces, wanted in (
                (["に".encode(), "ほ".encode(), b"\r"], ["にほ", {"key": "return"}]),
                ([b"\x1b", b"x"], [{"key": "escape"}, "x"]),
                ([b"\x1bx"], [{"key": "option-x"}]),
                ([b"\x03", b"\x1b[D", b"\x1bOA", b"\x7f"],
                 [{"key": "control-c"}, {"key": "left"}, {"key": "up"}, {"key": "delete"}]),
                ([b"a\x1b[200~x\r", b"y\x1b[201~", b"b"], ["a", {"paste": "x\ry"}, "b"]),
                ([b"\x1b[13;2u", b"\x1b[97;5:3u"], [{"key": "shift-return"}, {"key": "control-a", "state": "lift"}]),
                ([b"\xe3\x81"], ["\\xe3\\x81"])):
            self.assertEqual(received.items_of(pieces), wanted)

    def test_a_held_key_comes_any_number_of_times(self):
        left, some = {"key": "left"}, {"key": "left", "at-least": 2}
        for found, right in ((["a", left, left, left, "b"], True), (["a", left, "b"], False), (["a", left, left], False)):
            self.assertEqual(received.allows(["a", some, "b"], found), right, found)
        self.assertTrue(received.allows([{"one-of": ["a", "b"]}, some], ["b", left, left]))
        self.assertEqual(received.shown([some]), "⟨left ×2+⟩")

    def test_deletes_are_carried_out_as_a_line_editor_does(self):
        delete = {"key": "delete"}
        self.assertEqual(received.settled(["ㅎ", delete, "하", delete, "한ㄱ", delete, "글", {"key": "return"}]),
                         ["한글", {"key": "return"}])
        self.assertEqual(received.settled([delete, "a", delete, delete, "b"]), [delete, delete, "b"])

    def test_a_line_for_the_table(self):
        self.assertEqual(received.shown(["に", {"key": "return"}, {"paste": "a"}]), "に⟨return⟩⟨paste a⟩")
        self.assertEqual(received.joined(["a", "", "b", {"key": "up"}, "c"]), ["ab", {"key": "up"}, "c"])


class TableTest(unittest.TestCase):
    SUITE = {"name": "s", "scenarios": [
        {"id": "a", "language": ["ja", "en"], "surface": "find", "steps": [{"field": "find:0", "shows": "に"}],
         "expect": {"terminals": {"A": ["x", {"key": "return"}]}}},
        {"id": "b", "language": "en", "surface": "terminal", "steps": ["type:|"], "expect": {}}]}

    def test_builds_stand_side_by_side(self):
        old = {"build": "old", "commit": OLD, "error": "it `broke`", "scenarios": [
            {"id": "a", "verdict": "fail", "problems": ["p"], "arrived": {"A": ["x"]},
             "fields": [{"field": "find:0", "expected": "に", "shows": None, "right": False, "at": "step 1"}]},
            {"id": "b", "verdict": "blocked", "problems": ["no | here"]}]}
        new = {"build": "new", "commit": "", "scenarios": [
            {"id": "a", "verdict": "pass", "problems": [], "arrived": {"A": ["x", {"key": "return"}]}, "fields": []}]}
        found = table.merge(self.SUITE, [old, new])
        self.assertEqual(found["rows"][0]["expected"], "A: x⟨return⟩; find:0 shows に")
        self.assertEqual(found["rows"][0]["builds"][0]["got"], "A: x; find:0 shows no field")
        self.assertEqual([cell["verdict"] for cell in found["rows"][1]["builds"]], ["blocked", "missing"])
        text = table.markdown(found)
        self.assertIn("**old** (2c5fd08a6ec8): 0 passed, 1 failed, 1 not driven, 0 not played", text)
        self.assertIn("- by language: ja 1/1", text)
        self.assertIn("no \\| here", text)
        self.assertIn("it &#96;broke&#96;", text)


class CallbacksTest(unittest.TestCase):
    def key(self, usage, characters="", modifiers=0):
        return [{"usage": usage, "characters": characters, "modifiers": modifiers}]

    def test_the_order_of_keys_and_calls_can_be_read(self):
        lines = [{"t": 90.0, "event": "becomeFirstResponder", "view": "V", "in": ""},
                 {"t": 100.0, "event": "down", "keys": self.key(17, "n"), "late": 3, "in": ""},
                 {"t": 101.5, "event": "setMarkedText", "string": "n", "in": "down"},
                 {"t": 150.0, "event": "down", "keys": self.key(19, "P", 3 << 17 & ~(1 << 18) | 1 << 20), "late": 45,
                  "in": ""}]
        self.assertEqual(callbacks.render(lines).splitlines(), [
            "    -10.0  becomeFirstResponder V", "      0.0  down n", '      1.5    setMarkedText "n"',
            "     50.0  down shift-command-P (waited 45 ms)"])
        self.assertEqual(callbacks.marked_at(lines), [("shift-command-P", "n")])

    def app(self, routes, marked=True):
        return {"event": "app", "routes": routes, "marked": marked}

    def test_only_the_question_about_a_press_is_answered_with_none(self):
        down = {"t": 1.0, "event": "down", "keys": self.key(80), "in": ""}
        handed_on = {"t": 1.1, "event": "to UIKit", "keys": self.key(80), "in": "down"}
        asked = {"t": 1.2, "event": "asked", "marked": 1, "in": "down>to UIKit"}
        right = [down, self.app(True), handed_on, self.app(False), asked, self.app(False)]
        self.assertEqual(callbacks.misrouted(right), [])
        self.assertIn("app marked (answered none: a press is routed)", callbacks.render(right, questions=True))
        self.assertNotIn("app", callbacks.render(right))
        # UIKit asks before herdr-uikit did: its own question comes right before the line `asked`.
        self.assertEqual(callbacks.misrouted([down, self.app(False), asked, self.app(True), handed_on]), [])
        self.assertEqual(callbacks.misrouted([down, self.app(False), handed_on]),
                         ["left: went to UIKit unheard, text was marked"])
        self.assertEqual(callbacks.misrouted([down, self.app(True), handed_on, self.app(True), asked]),
                         ["after left: UIKit was told that no text is marked"])
        self.assertEqual(callbacks.misrouted([down, handed_on, self.app(True)]),
                         ["after left: somebody was told that no text is marked"])
        self.assertEqual(callbacks.misrouted([down, handed_on, self.app(True, marked=False)]), [])


class TestBuildTest(unittest.TestCase):
    def test_it_fits_the_old_build(self):
        import tempfile
        root = HERE.parents[2]
        with tempfile.TemporaryDirectory() as folder:
            names = {name for name, _, _ in test_build.KINDS["old"][0]}
            for name in names:
                shown = subprocess.run(["git", "show", f"{OLD}:{test_build.SOURCE}{name}"], cwd=root,
                                       capture_output=True, check=False)
                if shown.returncode:
                    self.skipTest("the old commit is not in this clone")
                path = Path(folder) / test_build.SOURCE / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(shown.stdout)
            kind, texts = test_build.edited(Path(folder))
            self.assertEqual((kind, len(texts)), ("old", len(names)))
            for path, text in texts.items():
                path.write_text(text)
            self.assertTrue(test_build.ready(Path(folder)))

    def test_a_tree_it_does_not_fit_is_an_error(self):
        import tempfile
        with tempfile.TemporaryDirectory() as folder, self.assertRaises(test_build.PlaceError):
            test_build.edited(Path(folder))


if __name__ == "__main__":
    unittest.main()
