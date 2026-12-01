"""Tests of touch-selection-check.py's parser and verdicts. The positive sample is a real
Simulator run's output (fixtures/touch-selection-sample.txt: its TOUCH_CASE lines and the peer
records); each negative corrupts one field of it. These never claim a Simulator run themselves."""
import copy
import importlib.util
import json
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("touch_check", Path(__file__).with_name("touch-selection-check.py"))
touch = importlib.util.module_from_spec(spec)
spec.loader.exec_module(touch)

SAMPLE = Path(__file__).with_name("fixtures") / "touch-selection-sample.txt"


def sample():
    """(stdout lines, peer records) of the retained real run."""
    stdout, records = [], []
    for line in SAMPLE.read_text().splitlines():
        if line.startswith("TOUCH_CASE "):
            stdout.append(line)
        elif line.startswith("PEER "):
            records.append(json.loads(line[5:]))
    return "\n".join(stdout), records


def failing(checked):
    return sorted(name for name, (ok, _) in checked.items() if not ok)


def mouse(kind, lines):
    return {"Mouse": {"kind": kind, "position": {"Cell": {"column": 3, "row": 4}},
                      "geometry": None, "modifiers": 0, "lines": lines}}


def pane(*events):
    return {"ClientShellPaneInput": {"pane_id": "w1:p1", "events": list(events)}}


class TouchSelectionCheck(unittest.TestCase):
    def setUp(self):
        stdout, self.records = sample()
        self.found, errors = touch.cases(stdout)
        self.assertEqual(errors, [])

    def test_the_retained_real_run_passes(self):
        self.assertEqual(failing(touch.verdicts(self.found, self.records)), [])

    def test_cases_reject_repeats_and_garbage(self):
        stdout, _ = sample()
        first = stdout.splitlines()[0]
        _, errors = touch.cases(stdout + "\n" + first + "\nTOUCH_CASE broken {")
        self.assertEqual(len(errors), 2)

    def test_a_missing_case_fails(self):
        for name in ("forward", "reverse-copy", "hold", "after-pan"):
            found = copy.deepcopy(self.found)
            del found[name]
            self.assertIn("cases", failing(touch.verdicts(found, self.records)), name)

    def test_a_range_that_did_not_grow_or_is_still_dragging_fails(self):
        found = copy.deepcopy(self.found)
        found["forward"]["selection"]["end"] = found["forward"]["selection"]["anchor"]
        self.assertIn("forward", failing(touch.verdicts(found, self.records)))
        found = copy.deepcopy(self.found)
        found["reverse"]["selection"]["dragging"] = True
        self.assertIn("reverse", failing(touch.verdicts(found, self.records)))
        found = copy.deepcopy(self.found)
        found["hold"]["selection"]["owned"] = True
        self.assertIn("hold", failing(touch.verdicts(found, self.records)))

    def test_a_reverse_drag_must_run_backwards(self):
        found = copy.deepcopy(self.found)
        s = found["reverse"]["selection"]
        s["anchor"], s["end"] = s["end"], s["anchor"]
        self.assertIn("reverse", failing(touch.verdicts(found, self.records)))

    def test_the_pasteboard_must_hold_the_selected_bytes_once(self):
        found = copy.deepcopy(self.found)
        found["forward-copy"]["clipboard"]["sha256"] = "0" * 64
        self.assertIn("forward-copy", failing(touch.verdicts(found, self.records)))
        found = copy.deepcopy(self.found)
        found["reverse-copy"]["clipboard"]["bytes"] += 1
        self.assertIn("reverse-copy", failing(touch.verdicts(found, self.records)))
        found = copy.deepcopy(self.found)
        found["forward-copy"]["copied"] += 1
        self.assertIn("forward-copy", failing(touch.verdicts(found, self.records)))
        found = copy.deepcopy(self.found)
        found["forward-copy"]["clipboard"] = None
        self.assertIn("forward-copy", failing(touch.verdicts(found, self.records)))

    def test_both_directions_must_select_the_same_cells(self):
        found = copy.deepcopy(self.found)
        found["reverse"]["selection"]["sha256"] = "f" * 64
        self.assertIn("both-ways", failing(touch.verdicts(found, self.records)))

    def test_every_case_must_be_a_new_claim(self):
        found = copy.deepcopy(self.found)
        found["hold"]["claimed"] = found["reverse"]["claimed"]
        self.assertIn("claims", failing(touch.verdicts(found, self.records)))

    def test_select_must_end(self):
        found = copy.deepcopy(self.found)
        found["select-off"]["selecting"] = True
        self.assertIn("select-off", failing(touch.verdicts(found, self.records)))

    def test_any_input_before_marker_a_fails(self):
        for leak in (pane(mouse("ScrollUp", 2)), pane({"TextCommit": "x"}), pane({"Paste": "y"})):
            records = [leak] + self.records
            self.assertIn("no-input-while-selecting", failing(touch.verdicts(self.found, records)), leak)

    def test_the_pan_after_select_off_must_scroll(self):
        records = [r for r in self.records
                   if not any(item[0] == "mouse" for item in touch.peer_events(r))]
        self.assertIn("scroll-after-select-off", failing(touch.verdicts(self.found, records)))

    def test_lost_markers_fail(self):
        records = [r for r in self.records if ("text", "a") not in touch.peer_events(r)]
        checked = failing(touch.verdicts(self.found, records))
        self.assertIn("no-input-while-selecting", checked)
        self.assertIn("scroll-after-select-off", checked)
        self.assertEqual(failing(touch.verdicts(self.found, [])),
                         ["no-input-while-selecting", "scroll-after-select-off"])

    def test_an_empty_test_run_is_recognised(self):
        self.assertTrue(touch.ran_nothing("Test Suite 'SmokeQA' passed\n\t Executed 0 tests, with 0 failures"))
        self.assertFalse(touch.ran_nothing("Test Case '-[SmokeOracle.SmokeQA testTouchSelectionMatrix]' passed\n"
                                           "\t Executed 1 test, with 0 failures"))

    def test_peer_events_read_only_pane_input(self):
        self.assertEqual(touch.peer_events(pane(mouse("ScrollUp", 3), {"TextCommit": "a"}, {"Paste": "p"})),
                         [("mouse", "ScrollUp", 3), ("text", "a"), ("other", "Paste")])
        self.assertEqual(touch.peer_events({"ClientShellEndpointRequest": {"request": "{}"}}), [])
        self.assertEqual(touch.peer_events([]), [])


if __name__ == "__main__":
    unittest.main()
