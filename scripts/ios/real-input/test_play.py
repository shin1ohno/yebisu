import json
from pathlib import Path
import sys
import unittest
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from bench import BenchError  # noqa: E402
from client import usage  # noqa: E402
from fixture_host import Log  # noqa: E402
import play  # noqa: E402
import run  # noqa: E402


class Host:
    """A machine without a network."""
    kind = "herdr2"
    holding = False

    def __init__(self, name):
        self.name, self.target = name, f"me@{name}"
        self.gate = mock.Mock()
        self.reset = self.release_frames = self.hold_frames = mock.Mock()


class App:
    """A bench whose app types plain letters into terminal A, or into Find while that is open."""

    def __init__(self, log, one, deaf=False):
        self.log, self.one, self.deaf = log, one, deaf
        self.sent, self.find, self.is_open = [], "", False
        self.keys = self
        self.hands = mock.Mock()
        self.shots, self.held = [], set()

    # The key sender

    def _send(self, *lines):
        self.sent += lines
        for line in lines:
            verb, code = line.split()
            if verb == "sleep":
                continue
            if code in ("224", "227"):  # Control and Command: what comes with them is no text.
                (self.held.add if verb == "down" else self.held.discard)(code)
            if self.held:
                continue
            letter = next((letter for letter in "abcdefghijklmnopqrstuvwxyz" if usage(letter) == int(code)), None)
            if verb != "down" or letter is None or self.deaf:
                continue
            if self.is_open:
                self.find += letter
            else:
                self.log.add(self.one.name, "t1", 1, letter.encode())

    # The app

    def state(self):
        return {"connected": True, "surface": 1, "host": self.one.target, "pane": "t1",
                "texts": {"find": [self.find]} if self.is_open else {}, "frames": {}}

    def wait(self, what, check, limit=0, every=0):
        state = self.state()
        if not check(state):
            raise BenchError(what)
        return state

    def keep_screen(self, name):
        self.shots.append(name)

    def terminate(self):
        self.sent = []

    def launch(self, more):
        self.environment = more

    def write_state(self, machines):
        self.hosts = [machine.target for machine in machines]

    def set_sources(self, entries):
        self.sources = entries


def scenario(steps, **expect):
    return {"id": "x", "language": "en", "surface": "terminal", "pace": "fast", "steps": steps, "expect": expect}


class PlayTest(unittest.TestCase):
    def setUp(self):
        for name in ("LOOK", "QUIET", "PATIENCE"):
            self.enterContext(mock.patch.object(play, name, 0.01))
        self.enterContext(mock.patch.object(play.time, "sleep"))
        self.log = Log()
        self.machines = {"herdr2": Host("qa-one"), "other": Host("qa-two")}
        self.app = App(self.log, self.machines["herdr2"])

    def play(self, entry):
        return play.play(self.app, self.machines, self.log, entry)

    def test_what_arrives_as_expected_passes(self):
        result = self.play(scenario(["type:ab", "press:c", "lift:c"], terminals={"A": ["abc"]}))
        self.assertEqual((result["verdict"], result["arrived"]), ("pass", {"A": ["abc"]}))
        self.assertEqual(self.app.sources, ["en_US@sw=QWERTY;hw=Automatic"])

    def test_text_nobody_expected_fails_as_missing_text_does(self):
        result = self.play(scenario(["type:ab"], terminals={"B": ["ab"]}))
        self.assertEqual(result["verdict"], "fail")
        self.assertEqual(result["problems"], ["A received ab, expected nothing", "B received nothing, expected ab"])

    def test_a_field_is_read_where_the_scenario_says_so(self):
        self.app.is_open = True
        result = self.play(scenario(["type:ab", {"field": "find:0", "shows": "ab"}, "type:c"],
                                    fields={"find:0": "ab"}))
        self.assertEqual(result["problems"], ["find:0 shows 'abc', expected 'ab' (the end)"])

    def test_a_bench_that_fails_says_nothing_about_the_app(self):
        result = self.play(scenario(["press:a", "close"], terminals={"A": ["a"]}))
        self.assertEqual(result["verdict"], "blocked")
        self.assertEqual(result["problems"], ["step 2, close: nothing is open"])
        self.assertEqual(self.app.sent[-1], f"up {usage('a')}")

    def test_a_person_holds_keys_and_a_shortcut_is_the_same_in_every_language(self):
        entry = {**scenario(["key:control-c"]), "language": "ko", "pace": "person"}
        self.play(entry)
        self.assertEqual(self.app.sent, ["down 224", "down 6", "sleep 60", "up 6", "up 224", "sleep 80"])

    def test_keys_and_pauses_in_a_row_are_one_block(self):
        blocks = []
        with mock.patch.object(App, "_send", lambda app, *lines: blocks.append(list(lines))):
            self.play(scenario(["type:a", "wait:340", "key:return", {"field": "find:0", "shows": "x"}, "wait:5", "key:b",
                                "wait:20000"]))
        a, b = usage("a"), usage("b")
        self.assertEqual(blocks, [[f"down {a}", f"up {a}", "sleep 340", "down 40", "up 40"],
                                  ["sleep 5", f"down {b}", f"up {b}"]])

    def test_a_shortcut_that_opens_nothing_is_a_fault_and_typing_goes_on(self):
        entry = {**scenario(["key:open:find", "type:ab"]), "pace": "person"}
        result = self.play(entry)
        self.assertEqual(result["problems"], ["the shortcut opened no find (step 1, key:open:find)",
                                              "A received ab, expected nothing"])

    def test_either_of_two_texts_can_be_right(self):
        entry = scenario(["type:ab"], terminals={"A": [{"one-of": ["ab", "cd"]}]})
        self.assertEqual(self.play(entry)["verdict"], "pass")
        entry["expect"] = {"terminals": {"A": ["a", {"one-of": ["c", "d"]}]}}
        self.assertEqual(self.play(entry)["problems"], ["A received ab, expected ac or d"])
        self.app.is_open = True
        for shows, verdict in ((["ab", "x"], "pass"), (["x", "y"], "fail")):
            self.app.find = ""
            look = {"field": "find:0", "shows": shows}
            self.assertEqual(self.play(scenario(["type:ab", look]))["verdict"], verdict)

    def test_the_app_gets_what_was_copied_when_it_starts(self):
        self.play(scenario(["clipboard:hello: you", "type:a"]))
        self.assertEqual(self.app.environment, {"YEBISU_REAL_INPUT_COPY": "hello: you"})
        self.play(scenario(["type:a"]))
        self.assertEqual(self.app.environment, {})

    def test_the_language_is_switched_as_often_as_it_takes(self):
        entry = {**scenario(["switch-source:ko", "type:ㅎ"]), "language": ["en", "ja", "ko"]}
        self.play(entry)
        self.assertEqual([line for line in self.app.sent if line == "down 44"], ["down 44"] * 2)
        self.assertIn(f"down {usage('g')}", self.app.sent)


class FirstLanguageTest(unittest.TestCase):
    def test_the_source_of_the_scenario_before_is_left(self):
        for used, presses in ((["ja-JP"], 0), (["en-US", "ja-JP"], 1), ([None], 0)):
            bench = mock.Mock()
            bench.state.side_effect = [{"key_bar": {"language": language}} for language in used]
            player = mock.Mock(languages=["ja", "en"], bench=bench)
            with mock.patch.object(play.time, "sleep"):
                play.Player.use_first_language(player)
            self.assertEqual(player.keyboard.key.call_count, presses, used)

    def test_a_source_that_never_comes_is_said(self):
        player = mock.Mock(languages=["ja", "en"])
        player.bench.state.return_value = {"key_bar": {"language": "en-US"}}
        with mock.patch.object(play.time, "sleep"), self.assertRaises(play.BenchError):
            play.Player.use_first_language(player)


class TwiceTest(unittest.TestCase):
    def decide(self, *verdicts, steps=(), held=()):
        """`held`: for how long a key was down in each try, in ms."""
        results = [{"id": "x", "seconds": 1, "problems": [], "arrived": {}, "fields": [], "verdict": verdict}
                   for verdict in verdicts]
        path = Path(self.enterContext(__import__("tempfile").TemporaryDirectory())) / "trace"
        with mock.patch.object(run.play, "play", side_effect=results), mock.patch.object(run, "say"):
            bench = mock.Mock(callbacks=lambda name: name)
            key = {"usage": 17, "characters": "n", "modifiers": 0}
            log = iter([[{"event": "down", "keys": [key], "t": 5}, {"event": "up", "keys": [key], "t": 5 + time}]
                        for time in held or [60] * len(verdicts)])
            with mock.patch.object(run.callbacks, "read", lambda kept: next(log)):
                return run.play_one(bench, {}, Log(), {"id": "x", "steps": list(steps)}, path)["verdict"]

    def test_only_what_did_not_pass_is_played_again(self):
        self.assertEqual(self.decide("pass"), "pass")
        self.assertEqual(self.decide("fail", "fail"), "fail")
        self.assertEqual(self.decide("fail", "pass"), "unstable")
        self.assertEqual(self.decide("blocked", "pass"), "pass")
        self.assertEqual(self.decide("blocked", "fail"), "fail")
        self.assertEqual(self.decide("fail", "blocked"), "fail")
        self.assertEqual(self.decide("blocked", "blocked"), "blocked")

    def test_a_try_does_not_count_if_the_machine_held_a_key_too_long(self):
        self.assertEqual(self.decide("fail", "pass", held=(900, 60)), "pass")
        self.assertEqual(self.decide("fail", "fail", "fail", held=(900, 60, 60)), "fail")
        self.assertEqual(self.decide(*["fail"] * 5, held=[900] * 5), "blocked")
        self.assertEqual(self.decide("pass", held=(900,)), "pass")
        # Here the scenario holds the key.
        self.assertEqual(self.decide("fail", "pass", steps=["press:n"], held=(900, 900)), "unstable")
        self.assertEqual(self.decide("fail", "pass", steps=["press:n"], held=(9000, 900)), "pass")

    def test_three_launches_that_fail_are_enough(self):
        def results(*at):
            return [{"verdict": "blocked", "at": place} for place in at]
        self.assertFalse(run.never_started(results("launch", "launch")))
        self.assertFalse(run.never_started(results("launch", "step 1, open:find", "launch")))
        self.assertTrue(run.never_started(results("step 1, close", "launch", "launch", "launch")))

    def test_a_part_of_a_name_chooses(self):
        entries = [{"id": name, "steps": []} for name in ("ja.find.a", "en.find.a", "ja.terminal.b")]
        self.assertEqual([entry["id"] for entry in run.chosen(entries, "ja.,en.find")], [
            "ja.find.a", "en.find.a", "ja.terminal.b"])
        self.assertEqual(json.dumps(run.chosen(entries, "")), json.dumps(entries))


if __name__ == "__main__":
    unittest.main()
