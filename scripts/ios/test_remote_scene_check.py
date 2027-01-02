"""remote-scene-check.py's judging, from made-up observations, records and screenshots alone."""
import copy
import importlib.util
import json
from pathlib import Path
import re
import unittest

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("remote_scene_check", HERE / "remote-scene-check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

WINDOW = [1376, 1032]
ROOM = [0.0, 68.0, 1376.0, 892.0]
CTRL = {"ctrl": True}


def truth():
    """Two pictures of 2388 by 1668 pixels, red and green, with 144 known points each."""
    points = [(100 + 180 * column, 80 + 130 * row) for column in range(12) for row in range(12)]
    return {"width": 2388, "height": 1668, "scale": 2.0, "pictures": [
        {"operations": 900, "probes": [[x, y, 200, 10, 20] for x, y in points]},
        {"operations": 700, "probes": [[x, y, 10, 200, 20] for x, y in points]},
        {"operations": 800, "probes": []}]}


def observed():
    frames = {"first": 1, "tapped": 2, "held": 3, "control": 4, "keyboard": 4, "typed": 5, "returned": 6}
    obs = {}
    for step in check.STEPS:
        remote = None if step == "closed" else {
            "live": True, "omitted": 0, "frame": frames[step], "picture": ROOM, "operations": 900}
        obs[step] = {"step": step, "remote": remote, "keyboard": 380 if step == "keyboard" else 0,
                     "peer_inputs": 3, "window": WINDOW}
    obs["tapped"]["tap"] = [0.25, 0.4]
    return obs


def said():
    key = {"t": "key_down", "win": 1, "key": "right"}
    return [
        {"t": "hello"},
        {"t": "press", "win": 1, "x": 298.5, "y": 333.6},
        {"t": "release", "win": 1, "x": 298.5, "y": 333.6},
        {**key, "repeat": False}, *[{**key, "repeat": True}] * 5, {"t": "key_up", "win": 1, "key": "right"},
        {"t": "modifiers", "win": 1, "mods": CTRL},
        {"t": "press", "win": 1, "x": 597, "y": 417, "mods": CTRL},
        {"t": "release", "win": 1, "x": 597, "y": 417, "mods": CTRL},
        {"t": "modifiers", "win": 1, "mods": {}},
        {"t": "key_down", "win": 1, "key": "q", "text": "q", "repeat": False},
        {"t": "key_up", "win": 1, "key": "q"},
        {"t": "visible", "win": 1, "on": False}, {"t": "visible", "win": 1, "on": True},
    ]


def shots(change=lambda step, x, y, color: color):
    """What the Simulator would show: the picture's colour, two pixels to a point."""
    colors = {"first": (201, 12, 20), "tapped": (10, 198, 21)}
    return {step: (WINDOW[0] * 2, lambda x, y, step=step: change(step, x, y, colors[step])) for step in colors}


def judged(obs=None, controls=None, peer=(), known=None, pictures=None):
    return check.judge(obs or observed(), said() if controls is None else controls, list(peer), known or truth(),
                       shots() if pictures is None else pictures)


class JudgeTests(unittest.TestCase):
    def failed(self, verdicts):
        return [case for case in check.CASES if not verdicts[case][0]]

    def test_a_good_run_passes_every_case(self):
        verdicts = judged()
        self.assertEqual(sorted(verdicts), sorted(check.CASES))
        self.assertEqual(self.failed(verdicts), [], verdicts)

    def test_each_defect_fails_its_own_case(self):
        def step(name, **changes):
            obs = observed()
            obs[name]["remote"].update(changes)
            return {"obs": obs}

        def without(kind):
            return {"controls": [c for c in said() if c["t"] != kind]}

        far = copy.deepcopy(said())
        far[1]["x"] += 60
        stuck = observed()
        stuck["typed"]["keyboard"] = 380
        open_still = observed()
        open_still["closed"]["remote"] = {"live": True}
        leaked = observed()
        leaked["returned"]["peer_inputs"] = 4
        cases = [
            (step("first", omitted=3), ["R1-first-picture"]),
            (step("first", operations=901), ["R1-first-picture"]),
            (step("first", operations=0), ["R1-first-picture"]),
            (step("tapped", frame=1), ["R2-tap"]),
            ({"controls": far}, ["R2-tap"]),
            ({"controls": [c for c in said() if not c.get("repeat")]}, ["R3-held-key"]),
            (without("key_up"), ["R3-held-key"]),
            (without("modifiers"), ["R4-control-tap"]),
            ({"obs": stuck}, ["R5-keyboard"]),
            (step("returned", live=False), ["R6-return"]),
            (without("visible"), ["R6-return"]),
            ({"obs": open_still}, ["R7-way-back"]),
            ({"obs": leaked}, ["R8-terminal-silent"]),
            ({"peer": [{"ClientShellPaneInput": {"events": []}}]}, ["R8-terminal-silent"]),
        ]
        for arguments, wanted in cases:
            with self.subTest(wanted=wanted):
                self.assertEqual(self.failed(judged(**arguments)), wanted)

    def test_a_window_that_takes_text_gets_the_letter_as_text(self):
        obs = observed()
        obs["keyboard"]["remote"]["accepts_text"] = True
        self.assertFalse(judged(obs=obs)["R5-keyboard"][0], "as a key it is none")
        controls = [c for c in said() if c.get("key") != "q"] + [{"t": "commit", "win": 1, "text": "q"}]
        self.assertTrue(judged(obs=obs, controls=controls)["R5-keyboard"][0])
        self.assertFalse(judged(controls=controls)["R5-keyboard"][0])

    def test_a_new_connection_after_a_long_absence_counts_as_a_return(self):
        controls = [c for c in said() if c["t"] != "visible"] + [{"t": "hello"}]
        self.assertTrue(judged(controls=controls)["R6-return"][0])

    def test_pixels_must_be_where_the_host_painted_them(self):
        # The picture begins at 91 pt and 96 pt of the window: (1376 - 1194) / 2, 68 + (892 - 834) / 2.
        def moved(step, x, y, color):
            inside = x >= 2 * (91 + 60)
            return color if inside else (0, 0, 0)
        ok, reason = judged(pictures=shots(moved))["R9-pixels"]
        self.assertFalse(ok)
        self.assertIn("another colour", reason)

        def one_wrong(step, x, y, color):
            return (0, 0, 0) if (x, y) == (2 * 91 + 100, 2 * 97 + 80) else color
        ok, reason = judged(pictures=shots(one_wrong))["R9-pixels"]
        self.assertTrue(ok, reason)
        self.assertIn("143 of 144", reason)
        self.assertFalse(judged(pictures={})["R9-pixels"][0])

    def test_a_picture_that_had_to_shrink_is_not_compared(self):
        obs = observed()
        obs["first"]["remote"]["picture"] = [0, 68, 1032, 1200]
        ok, reason = judged(obs=obs)["R9-pixels"]
        self.assertFalse(ok)
        self.assertIn("no picture", reason)

    def test_too_few_known_points_prove_nothing(self):
        known = truth()
        known["pictures"][0]["probes"] = known["pictures"][0]["probes"][:20]
        self.assertFalse(judged(known=known)["R9-pixels"][0])


class ReadingTests(unittest.TestCase):
    def test_lines_and_records_are_read_past_noise(self):
        line = "t = 1.2 s REMOTE_OBS " + json.dumps({"step": "first", "remote": {"live": True}})
        found = check.observations("noise\nREMOTE_OBS not json\n" + line)
        self.assertEqual(list(found), ["first"])
        records = [{"kind": "terminal"}, {"kind": "remote-input", "control": {"t": "hello"}}, 3]
        self.assertEqual(check.sent(records), [{"t": "hello"}])

    def test_nothing_recorded_fails_every_case(self):
        verdicts = check.judge({}, [], [], truth(), {})
        self.assertEqual([case for case in check.CASES if verdicts[case][0]], [])

    def test_the_swift_test_records_every_step(self):
        swift = (HERE / "smoke-qa/Tests/SmokeQA+RemoteScene.swift").read_text()
        steps = re.findall(r'record\(qa, app, "(\w+)"', swift)
        self.assertEqual(tuple(steps), check.STEPS)
        self.assertIn('environment["REMOTE_SCENE_FILE"]', swift)
        replay = (HERE.parents[1] / "crates/yebisu/src/remote_scene/replay.rs").read_text()
        name = re.search(r'VARIABLE: &str = "(\w+)"', replay).group(1)
        self.assertIn(f'"{name}": recording', swift)


if __name__ == "__main__":
    unittest.main()
