"""The app opens a window again after its last one closed, read from app.rs as text, and
reopen-check.py's own verdicts. Runs on any host without a Simulator."""
import importlib.util
from pathlib import Path
import unittest

HERE = Path(__file__).resolve().parent
APP = HERE.parents[1] / "crates/yebisu/src/app.rs"
SPEC = importlib.util.spec_from_file_location("reopen_check", HERE / "reopen-check.py")
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)


def run_body():
    """app.rs's `run`, up to the end of the function."""
    text = APP.read_text()
    start = text.index("pub(crate) fn run() {")
    return text[start:text.index("\n}\n", start)]


class Registered(unittest.TestCase):
    def test_a_reopen_callback_is_registered_once_before_the_app_runs(self):
        body = run_body()
        self.assertEqual(body.count("herdr_uikit::application()"), 1, "positive control: this is the function that runs the app")
        self.assertEqual(body.count(".on_reopen("), 1, "a scene that connects after the last window closed gets no window")
        self.assertLess(body.index(".on_reopen("), body.index(".run("))

    def test_the_launch_and_the_callback_open_the_window_through_one_function(self):
        body = run_body()
        self.assertEqual(body.count("open_main_window(cx);"), 2)
        callback = body[body.index(".on_reopen("):body.index(".run(")]
        self.assertRegex(callback, r"if cx\.windows\(\)\.is_empty\(\) \{\s+open_main_window\(cx\);\s+\}")
        self.assertEqual(APP.read_text().count("cx.open_window("), 1)


# One view at a time, with a short interruption right after the launch.
PHASES = ["Foreground", "Active", "Inactive", "Active"] + ["Inactive", "Background", "Foreground", "Active"] * 2


def passing():
    """What the app's files hold after a pass: stderr, records, wire, core."""
    return ["\n".join([check.OPENED] * 3),
            [{"kind": "launch"}] + [{"kind": "lifecycle", "phase": phase} for phase in PHASES],
            [{"channel": 1, "terminal": "t1", "bytes": [ord(letter)]} for letter in check.LETTERS],
            [{"method": "terminal.list"}] + [{"method": "terminal.attach", "terminal": "t1", "known": True}] * 3]


class Verdicts(unittest.TestCase):
    def assert_one_problem(self, files, words):
        found = check.problems(*files)
        self.assertEqual(len(found), 1, found)
        self.assertIn(words, found[0])

    def test_a_pass_has_no_problem(self):
        self.assertEqual(check.problems(*passing()), [])

    def test_a_window_that_was_not_opened_again(self):
        files = passing()
        files[0] = check.OPENED
        self.assert_one_problem(files, "1 windows opened, expected 3")

    def test_a_letter_that_arrived_twice_never_or_elsewhere(self):
        for change in (lambda wire: wire.append(wire[-1]), lambda wire: wire.pop(),
                       lambda wire: wire[-1].update(terminal="t2")):
            files = passing()
            change(files[2])
            self.assertTrue(any("each letter must arrive once" in problem for problem in check.problems(*files)))

    def test_a_closed_view_that_still_answers(self):
        for phases in (PHASES + ["Active"], PHASES + ["Background", "Foreground"], PHASES[:-4]):
            files = passing()
            files[1] = [{"kind": "lifecycle", "phase": phase} for phase in phases]
            self.assert_one_problem(files, "one view must answer each lifecycle phase")

    def test_a_closed_view_that_dials_again(self):
        files = passing()
        files[3].append({"method": "terminal.attach", "terminal": "t1", "known": True})
        self.assert_one_problem(files, "t1 attached 4 times, expected 3")

    def test_ready_needs_a_connected_terminal_in_an_active_window(self):
        state = {"screen": "terminal", "connected": True, "active": True, "surface": 3, "input_pane": "t1"}
        self.assertTrue(check.ready(state))
        for key in state:
            self.assertFalse(check.ready({**state, key: None}), key)
        self.assertFalse(check.ready({}))


if __name__ == "__main__":
    unittest.main()
