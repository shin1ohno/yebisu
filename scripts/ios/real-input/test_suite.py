from pathlib import Path
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import layouts  # noqa: E402
import play  # noqa: E402
import run  # noqa: E402
import suite  # noqa: E402


def file(**scenario):
    entry = {"id": "a", "language": "en", "surface": "terminal", "steps": ["type:ab"], "expect": {}, **scenario}
    return {"format": 1, "name": "test", "scenarios": [entry]}


class SuiteTest(unittest.TestCase):
    def problem(self, **scenario):
        found = suite.problems_of(file(**scenario))
        self.assertEqual(len(found), 1, found)
        return found[0]

    def test_the_suites_of_the_repository_are_right(self):
        for path in sorted((HERE / "suites").glob("*.json")):
            with self.subTest(path.name):
                suite.load(path)

    def test_a_scenario_can_say_everything_once(self):
        self.assertEqual(suite.problems_of(file(
            language=["ja", "en"], surface="find", host="herdr1", start="B", pace="fast", about="x",
            steps=["press:k", "lift:k", "switch-source", "key:control-shift-t", "press:open:find", "wait:200", "popup",
                   {"field": "find:0", "shows": "k"}, "switch-source:ja", "open:hosts", "tap-field:1"],
            expect={"terminals": {"A": ["か", {"key": "return"}, {"paste": "x"}, {"one-of": ["a", "b"]}]},
                    "fields": {"hosts:1": ""}})), [])

    def test_each_mistake_is_named_with_its_place(self):
        for words, change in (
                ("unknown step 'jump'", {"steps": ["jump"]}),
                ("a composition ends by a key", {"steps": ["accept"]}),
                ("no key 'nothing' on the en keyboard", {"steps": ["press:nothing"]}),
                ("the en keyboard has no key for に", {"steps": ["type:に"]}),
                ("one scenario uses either", {"steps": ["soft:a", "type:a"]}),
                ("the en software keyboard has no key for さ", {"steps": ["soft:さ"]}),
                ("one scenario has one `clipboard:`", {"steps": ["clipboard:a", "clipboard:b"]}),
                ("a list of the strings that are right", {"steps": [{"field": "search:0", "shows": ["a"]}]}),
                ("no shortcut opens 'rename'", {"steps": ["press:open:rename"]}),
                ("takes nothing after it", {"steps": ["drop:now"]}),
                ("needs `\"host\": \"herdr1\"`", {"steps": ["open:find"]}),
                ("no field 'find:1'", {"steps": [{"field": "find:1", "shows": ""}]}),
                ("no terminal 'C'", {"expect": {"terminals": {"C": []}}}),
                ("a list of texts", {"expect": {"terminals": {"A": "ab"}}}),
                ("unknown key 'steps2'", {"steps2": []}),
                ("`surface` has to be one of", {"surface": "sidebar"}),
                ("`language` has to be", {"language": "de"}),
                ("`expect` has to be an object", {"expect": None}),
        ):
            with self.subTest(words):
                self.assertIn(words, self.problem(**change))

    def test_every_step_has_a_player_and_every_language_a_source(self):
        for verb in suite.STEPS:
            self.assertTrue(hasattr(play.Player, "do_" + verb.replace("-", "_")), verb)
        self.assertEqual(set(layouts.SOURCES), set(layouts.TABLES))


    def test_the_software_keyboard_is_played_first(self):
        entries = [{"id": "b", "steps": ["type:a"]}, {"id": "a", "steps": [{"field": "find:0"}, "soft:a"]}]
        self.assertEqual([entry["id"] for entry in run.chosen(entries, "")], ["a", "b"])


class LayoutTest(unittest.TestCase):
    def test_the_character_on_the_cap_finds_the_key(self):
        for language, character, key in (("ko", "ㅎ", ("g", False)), ("ko", "ㅆ", ("t", True)),
                                         ("zh-zhuyin", "ㄋ", ("s", False)), ("ja-kana", "k", ("k", False)),
                                         ("fr", "q", ("a", False)), ("fr", "^", ("[", False)),
                                         ("fr", "1", ("1", True)), ("en", "?", ("/", True)), ("ja", "n", ("n", False))):
            self.assertEqual(layouts.key_for(character, language), key, character)
        self.assertIsNone(layouts.key_for("に", "en"))


if __name__ == "__main__":
    unittest.main()
