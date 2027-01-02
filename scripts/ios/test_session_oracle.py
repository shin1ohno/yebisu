"""session_oracle.py answers each question from a run that went well with PASS, and from a run with one thing wrong
with FAIL or NOT SHOWN for the question about that thing. The events have the shape that yebisu-check writes."""
import copy
import json
from pathlib import Path
import unittest

import session_oracle as oracle

ROOT = Path(__file__).resolve().parents[2]
COMMIT = "a" * 40
CATALOG = ["start.build", "keys.printf", "keys.text", "keys.emoji", "keys.arrow_held", "keys.ctrl_held", "keys.cat", "keys.escape",
           "ime.sentence"]
CARD = [236.0, 700.0, 560.0, 600.0]


class Scene:
    """A run as it is made: the test acts, the app records."""

    def __init__(self):
        self.run = oracle.Run(sessions=1, catalog=CATALOG, commit=COMMIT,
                              ingest=(1, "error: results from simulator prove nothing about a device\n", False))
        self.ms, self.gesture, self.keys, self.rows, self.view = 0, None, [], [], [1032.0, 1376.0]
        self.turn, self.card = "open", CARD

    def event(self, kind, **fields):
        self.ms += 10
        self.run.events.append({"ms": self.ms, "seq": len(self.run.events) + 1, "k": kind, **fields})

    def step(self, name, check=None, **fields):
        shown = {"page": "step", "gesture": self.gesture, "turn": self.turn, "card": self.card, "cursor": [310.0, 60.0, 8.0, 16.0],
                 "rows": [[text, 60.0 + 16 * at, 76.0 + 16 * at] for at, text in enumerate(self.rows)],
                 "seq": len(self.run.events), **(check or {})}
        self.run.steps.append({"step": name, "keys": self.keys, "check": shown, "viewport": self.view,
                               "input_mode": {"text_first_responder": True, "marked": ""}, **fields})
        self.keys = []

    def begin(self, gesture, *rows):
        self.gesture, self.rows = gesture, list(rows)
        # Once for the arranging, once for the hand's turn.
        for _ in range(2):
            self.event("gesture", id=gesture, attempt=1)
        self.step(f"{gesture}-begin")

    def strike(self, *names):
        for name in names:
            chord = {"(": "(", "K": "shift-k", "M": "shift-m"}.get(name, name)
            self.event("key", phase="down", chord=chord, origin="hardware", outcome="input_method")
            what = {"text": " " if name == "space" else name} if len(name) == 1 or name == "space" else {"key": {"chord": name, "phase": "down"}}
            self.event("received", at={"host": "h1", "pane": "p1"}, what=what)
            self.event("key", phase="up", chord=chord, origin="hardware", outcome="input_method")
            self.keys.append(name)

    def type_special(self, *names):
        """typeText: a key of the software keyboard, without a release."""
        for name in names:
            self.event("key", phase="down", chord=name, origin="software", outcome="terminal")
            self.event("received", at={"host": "h1", "pane": "p1"}, what={"key": {"chord": name, "phase": "down"}})
            self.keys.append("typed-" + name)

    def type(self, text):
        self.strike(*("space" if letter == " " else letter for letter in text))


def good():
    """The whole session as the test goes through it."""
    at = Scene()
    at.event("launch", pid=11)
    at.step("start", {"page": "start", "ready": True, "unfinished": False, "seq": None})
    at.event("gesture", id="start.build", attempt=1)
    at.event("auto", name="build", ok=True, detail=COMMIT)
    at.event("auto", name="device", ok=False, detail="iPad17,4 · 27.2")
    at.begin("keys.printf")
    at.event("touch", phase="ended", pointer="finger", x=400.0, y=200.0)
    at.type("printf ")
    at.step("keys.printf-card-before")
    at.event("touch", phase="ended", pointer="finger", x=480.0, y=1320.0, on="card")
    at.step("keys.printf-card-pill", {"pill": True, "card": [430.0, 1300.0, 176.0, 44.0]})
    at.step("keys.printf-card-after")
    at.type("'M1-once\\n'z")
    at.type_special("backspace", "enter")
    at.rows = ["h1/p1 $ printf 'M1-once\\n'", "M1-once", "h1/p1 $"]
    at.step("keys.printf-typed")
    at.event("answer", question="lines", choice="one_each")
    at.event("host", host="h1", did="open")
    at.begin("keys.text")
    at.event("focus", field="terminal", takes_text=False)
    at.event("focus", field="terminal", takes_text=True)
    at.type("fresh-156; Kilo (maru), ok?")
    at.rows = ["h1/p1 $ fresh-156; Kilo (maru), ok?"]
    at.step("keys.text-typed")
    at.begin("keys.emoji")
    at.step("rotation-before")
    at.view = [1376.0, 1032.0]
    at.event("geometry", width=1376.0, height=1032.0, columns=100, rows=40, terminal={"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0})
    at.card = [408.0, 420.0, 560.0, 560.0]
    at.step("rotation-landscape")
    at.view, at.card = [1032.0, 1376.0], CARD
    at.event("geometry", width=1032.0, height=1376.0, columns=83, rows=63, terminal={"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0})
    at.step("rotation-after")
    at.step("home-before")
    for phase in ("inactive", "background", "foreground"):
        at.event("lifecycle", phase=phase)
    # The frame that the step saw was drawn before the last of them was recorded.
    at.step("home-after")
    at.event("lifecycle", phase="active")
    at.step("keys.emoji-end")
    at.begin("keys.arrow_held")
    at.strike("up")
    at.step("keys.arrow_held-typed")
    at.begin("keys.ctrl_held")
    at.step("relaunch-before")
    at.step("relaunch-start", {"page": "start", "ready": True, "unfinished": True, "seq": None})
    at.event("launch", pid=12)
    at.step("relaunch-after", {"page": "setup"})
    at.begin("keys.ctrl_held")
    at.step("keys.ctrl_held-typed")
    at.begin("keys.cat")
    at.type("nekox")
    at.type_special("backspace", "enter")
    at.strike("left", "right", "up", "down", "ctrl-c")
    at.rows = ["h1/p1 $ cat", "neko", "neko", "h1/p1 $"]
    at.step("keys.cat-typed")
    at.begin("keys.escape")
    at.strike("i", "k")
    at.type_special("escape")
    at.rows = ["NORMAL  i 入力", "k"] + ["~"] * 58
    at.step("keys.escape-typed")
    at.step("japanese", {"page": "setup"}, composes=True)
    at.begin("ime.sentence")
    at.event("mark", field="terminal", text="今日は", selected=[0, 3], accepted=True)
    place = {"x": 400.0, "y": 92.0, "w": 48.0, "h": 16.0}
    at.event("candidate", range=[0, 3], offered=place, painted=place, area=place)
    at.step("ime.sentence-converted", input_mode={"text_first_responder": True, "marked": "今日は"})
    at.event("commit", field="terminal", text="今日は", composing=True, accepted=True)
    at.event("received", at={"host": "h1", "pane": "p1"}, what={"text": "今日は"})
    at.step("ime.sentence-confirmed")
    at.step("summary", {"page": "summary", "card": [0.0, 0.0, 1032.0, 1376.0]})
    claims = [{"gesture": gesture, "attempt": 1, "status": "fail" if gesture == "start.build" else "pass", "say": "機種名の記録",
               "why": "no device" if gesture == "start.build" else ""} for gesture in CATALOG]
    at.run.results = {"build": {"environment": "simulator", "commit": COMMIT, "model": "iPad17,4", "os": "27.2", "version": "0.1.1"},
                      "finished": True, "claims": claims}
    return at.run


def event(run, kind, nth=0, **fields):
    return [one for one in run.events if one["k"] == kind and all(one.get(key) == value for key, value in fields.items())][nth]


def drop(run, one):
    """The record without `one`, numbered as if it had never been there."""
    run.events.remove(one)
    for step in run.steps:
        if (step["check"].get("seq") or 0) >= one["seq"]:
            step["check"]["seq"] -= 1
    for at, left in enumerate(run.events):
        left["seq"] = at + 1


def last(run, step):
    return oracle.named(run, step)


def swap(run, name, value):
    for one in run.events:
        if one["k"] == "key" and one["chord"] == name:
            one.update(value)


# question -> [(what is wrong, how, the status, a word of the reason)]
BREAKS = {
    "the app reaches the start page": [
        ("no start page", lambda run: run.steps.remove(last(run, "start")), "NOT SHOWN", "did not come"),
        ("its buttons do not work", lambda run: last(run, "start")["check"].update(ready=False), "FAIL", "ready False"),
    ],
    "the automatic checks of the first stage give results": [
        ("one gives none", lambda run: drop(run, event(run, "auto", name="device")), "FAIL", "build ok"),
        ("the build is another one", lambda run: event(run, "auto", name="build").update(detail="b" * 40), "FAIL", "b" * 40),
        ("the Simulator passes for a device", lambda run: event(run, "auto", name="device").update(ok=True), "FAIL", "device ok"),
        ("no claim is decided", lambda run: run.results["claims"][0].update(status="not_observed"), "FAIL", "no result"),
    ],
    "the card is drawn": [
        ("one step without a card", lambda run: last(run, "keys.text-typed")["check"].update(card=None), "FAIL", "keys.text-typed: no card"),
        ("the card leaves the window", lambda run: last(run, "rotation-landscape")["check"].update(card=CARD), "FAIL", "rotation-landscape"),
    ],
    "the card hides nothing the gesture looks at": [
        ("over the cursor", lambda run: last(run, "keys.text-typed")["check"].update(card=[236.0, 40.0, 560.0, 300.0]), "FAIL", "the cursor"),
        ("over the output", lambda run: last(run, "keys.printf-typed")["check"].update(card=[236.0, 77.0, 560.0, 300.0]), "FAIL", "'M1-once'"),
        ("over the clause that was painted",
         lambda run: last(run, "ime.sentence-converted")["check"].update(card=[236.0, 90.0, 560.0, 300.0]), "FAIL", "the clause"),
        ("nothing was drawn", lambda run: last(run, "keys.cat-typed")["check"].update(rows=[]), "NOT SHOWN", "keys.cat"),
    ],
    "a tap on the card leaves the text input to the terminal": [
        ("the text view gives it up", lambda run: last(run, "keys.printf-card-pill")["input_mode"].update(text_first_responder=False),
         "FAIL", "first responder"),
        ("the focus moves", lambda run: event(run, "key", 14).update(k="focus", takes_text=False), "FAIL", "focus"),
        ("the touch counts for the app", lambda run: event(run, "key", 14).update(k="touch"), "FAIL", "touch"),
        ("an answer takes it", lambda run: event(run, "host").update(k="focus", takes_text=False), "FAIL", "after an answer"),
        ("nobody pressed it", lambda run: run.steps.remove(last(run, "keys.printf-card-pill")), "NOT SHOWN", "not pressed"),
    ],
    "struck keys are recorded as hardware keys, down and up": [
        ("they pass for the software keyboard", lambda run: swap(run, "n", {"origin": "software"}), "FAIL", "from software"),
        ("one release is missing", lambda run: drop(run, event(run, "key", phase="up", chord="ctrl-c")), "FAIL", "9 up from hardware"),
        ("one is recorded twice", lambda run: event(run, "key", phase="up", chord="ctrl-c").update(phase="down"), "FAIL", "11 down"),
        ("nothing was struck", lambda run: [step.update(keys=[]) for step in run.steps], "NOT SHOWN", "no key"),
    ],
    "struck keys arrive at the practice host": [
        ("one is lost", lambda run: drop(run, event(run, "received", what={"text": "f"})), "FAIL", "received \"print '"),
        ("Backspace is lost", lambda run: drop(run, event(run, "received", what={"key": {"chord": "backspace", "phase": "down"}})), "FAIL",
         "<enter>\""),
        ("another pane gets one", lambda run: event(run, "received").update(at={"host": "h1", "pane": "p2"}), "FAIL", "h1/p2"),
        ("Escape is out of XCUITest's reach", lambda run: drop(run, event(run, "received", what={"key": {"chord": "escape", "phase": "down"}})),
         "PASS", "Escape never came in keys.escape"),
    ],
    "rotation is recorded": [
        ("the record has no wide window", lambda run: drop(run, event(run, "geometry")), "FAIL", "False"),
        ("the window stays wide", lambda run: last(run, "rotation-after").update(viewport=[1376.0, 1032.0]), "FAIL", "1376"),
        ("the Simulator does not turn", lambda run: last(run, "rotation-landscape").update(viewport=[1032.0, 1376.0]), "NOT SHOWN", "did not turn"),
    ],
    "the Home Screen is recorded": [
        ("no background", lambda run: drop(run, event(run, "lifecycle", phase="background")), "FAIL", "['inactive'"),
        ("no return", lambda run: drop(run, event(run, "lifecycle", phase="active")), "FAIL", "foreground']"),
        ("the app started again", lambda run: event(run, "lifecycle", phase="inactive").update(k="launch", pid=99), "FAIL", "99"),
    ],
    "the next gesture works after both": [
        ("it is not arranged", lambda run: last(run, "keys.arrow_held-begin")["check"].update(turn="broken"), "FAIL", "broken"),
        ("its key does not arrive", lambda run: drop(run, event(run, "received", what={"key": {"chord": "up", "phase": "down"}})), "FAIL", "''"),
    ],
    "a relaunch in the middle continues": [
        ("a second record", lambda run: setattr(run, "sessions", 2), "FAIL", "2 session(s)"),
        ("nothing to go on with", lambda run: last(run, "relaunch-start")["check"].update(unfinished=False), "FAIL", "offered: False"),
        ("the app ended once more by itself", lambda run: run.events.insert(1, {**run.events[0], "pid": 99}), "FAIL", "99"),
        ("the test replaced a process before", lambda run: (run.events.insert(1, {**run.events[0], "pid": 99}),
                                                            run.steps.append({"step": "fresh-1-start", "check": {}})), "PASS", "99"),
        ("at another gesture", lambda run: last(run, "relaunch-after")["check"].update(gesture="keys.cat"), "FAIL", "False"),
        ("the start is not recorded", lambda run: drop(run, event(run, "launch", 1)), "FAIL", "[11]"),
    ],
    "the session goes on to its end": [
        ("it stops", lambda run: run.results.update(finished=False), "FAIL", "finished False"),
        ("a gesture is not reached", lambda run: run.results["claims"][-1].update(attempt=0), "FAIL", "not reached: ime.sentence"),
        ("the app cannot arrange one", lambda run: last(run, "keys.cat-begin")["check"].update(turn="broken", why="no host"), "FAIL", "no host"),
    ],
    "the Simulator's own Japanese input is recorded": [
        ("no marked text", lambda run: event(run, "mark").update(k="modifiers"), "FAIL", "0 marks"),
        ("the host gets another text", lambda run: event(run, "received", -1).update(what={"text": "京は"}), "FAIL", "京は"),
        ("the stage is not reached", lambda run: run.steps.remove(last(run, "japanese")), "NOT SHOWN", "not reached"),
    ],
    "the record is whole": [
        ("a hole", lambda run: run.events.pop(20), "FAIL", "gaps at [22]"),
        ("lost events", lambda run: event(run, "host").update(k="lost", count=7), "FAIL", "7 lost"),
        ("the clock goes back", lambda run: run.events[30].update(ms=1), "FAIL", "clock back at [31]"),
    ],
    "results.json names the Simulator": [
        ("it passes for an iPad", lambda run: run.results["build"].update(environment="device"), "FAIL", "device"),
        ("another build", lambda run: run.results["build"].update(commit="b" * 40), "FAIL", "b" * 12),
    ],
    "ingest.py refuses the results": [
        ("it takes them in", lambda run: setattr(run, "ingest", (0, "device-check/results/x.json", True)), "FAIL", "exit 0"),
        ("it refuses them for another reason", lambda run: setattr(run, "ingest", (1, "error: unknown items: x", False)), "FAIL", "unknown items"),
    ],
}


class VerdictTests(unittest.TestCase):
    def test_a_good_run_passes_every_question(self):
        self.assertEqual([line for line in oracle.verdict(good()) if line[1] != "PASS"], [])

    def test_each_question_notices_what_it_is_about(self):
        self.assertEqual(list(BREAKS), [question for question, _ in oracle.QUESTIONS])
        whole = good()
        for question, breaks in BREAKS.items():
            for what, wrong, status, word in breaks:
                with self.subTest(question=question, what=what):
                    run = copy.deepcopy(whole)
                    wrong(run)
                    found = {name: (answer, seen) for name, answer, seen in oracle.verdict(run)}[question]
                    self.assertEqual(found[0], status, found[1])
                    self.assertIn(word, found[1])

    def test_an_empty_run_passes_nothing(self):
        for question, status, seen in oracle.verdict(oracle.Run()):
            with self.subTest(question=question):
                self.assertEqual(status, "NOT SHOWN", seen)

    def test_evidence_of_another_shape_fails_its_question_only(self):
        run = good()
        last(run, "rotation-landscape")["viewport"] = {"w": 1376.0}
        found = {question: status for question, status, _ in oracle.verdict(run)}
        self.assertEqual(found["rotation is recorded"], "FAIL")
        self.assertEqual(found["the record is whole"], "PASS")

    def test_gestures_closed_as_not_possible_are_no_failure_of_the_session(self):
        run = good()
        last(run, "japanese")["composes"] = False
        found = {question: (status, seen) for question, status, seen in oracle.verdict(run)}
        self.assertEqual(found["the Simulator's own Japanese input is recorded"][0], "PASS")
        self.assertIn("not possible", found["the Simulator's own Japanese input is recorded"][1])

    def test_the_scope_is_said(self):
        for word in ("prove nothing", "input method", "hardware keyboard", "No item", "changes its state"):
            self.assertIn(word, oracle.SCOPE)


class ReadingTests(unittest.TestCase):
    def test_steps_are_found_inside_other_output_and_a_cut_line_is_left_out(self):
        text = ("Test Case '-[SmokeOracle.SmokeQA testDeviceSession]' started.\n"
                '12:00:01 DEVICE_SESSION_STEP {"step": "start", "keys": []}\nDEVICE_SESSION_STEP {"step": "cut", "ke\n'
                "DEVICE_SESSION_STEP 7\nQAAX settled\n")
        self.assertEqual([step["step"] for step in oracle.steps(text)], ["start"])

    def test_a_last_line_without_its_end_is_left_out_and_a_broken_one_is_not(self):
        self.assertEqual(oracle.events('{"seq": 1}\n{"seq": 2}\n{"se'), [{"seq": 1}, {"seq": 2}])
        with self.assertRaises(ValueError):
            oracle.events('{"seq": 1\n{"seq": 2}\n')

    def test_the_catalog_has_the_gestures_whose_keys_are_judged(self):
        shipped = oracle.catalog(ROOT)
        self.assertEqual(shipped[0], "start.build")
        self.assertIn("alone.launch", shipped)
        self.assertNotIn("alone.agent", shipped, "only the Mac's session asks for it")
        self.assertEqual([gesture for gesture in shipped if gesture in oracle.TYPED], list(oracle.TYPED))
        self.assertEqual(set(oracle.LOOKS_AT), set(oracle.TYPED))

    def test_claims_say_why_one_is_wrong(self):
        lines = oracle.claims(good().results)
        self.assertEqual(lines[0], "start.build #1: 1 fail\n    機種名の記録: no device")
        self.assertEqual(lines[1], "keys.printf #1: 1 pass")
        self.assertEqual(oracle.claims({}), [])


class ContractTests(unittest.TestCase):
    """What the judge reads is what the Swift test writes and the app publishes."""

    def setUp(self):
        tests = Path(__file__).with_name("smoke-qa") / "Tests"
        self.hand = (tests / "DeviceSessionHand.swift").read_text(encoding="utf-8")
        self.test = (tests / "SmokeQA+DeviceSession.swift").read_text(encoding="utf-8")
        self.card = (ROOT / "crates/yebisu/src/device_check/view_qa.rs").read_text(encoding="utf-8")

    def test_every_step_the_judge_asks_for_is_written(self):
        swift = self.hand + self.test
        self.assertIn(f'print("{oracle.MARK}" + ', self.hand)
        for step in ("start", "japanese", "home-before", "home-after", "rotation-before", "rotation-landscape", "rotation-after"):
            self.assertIn(f'note("{step}"', swift, step)
        self.assertIn('func relaunch(_ gesture: String, as name: String = "relaunch")', self.hand)
        self.assertIn('as: "fresh-\\(caught)")', self.test)
        for part in ("before", "start", "after"):
            self.assertIn(f'note("\\(name)-{part}")', self.hand, part)
        for part in ("-card-before", "-card-pill", "-card-after", "-begin", "-confirmed"):
            self.assertIn(f'\\(gesture){part}"', swift, part)
        self.assertIn('handleCard("keys.printf")', self.test)
        for gesture in oracle.TYPED:
            self.assertIn(f'note("{gesture}-typed")', self.test)

    def test_the_card_publishes_what_the_judge_reads(self):
        for name in ("page", "gesture", "turn", "why", "card", "cursor", "rows", "seq", "ready", "unfinished"):
            self.assertRegex(self.card, rf'(facts\["{name}"\] = |"{name}": )', name)

    def test_the_prompt_is_the_one_the_test_waits_for(self):
        self.assertIn(f'static let prompt = "{oracle.PROMPT}"', self.test)

    def test_the_record_is_read_by_the_names_it_is_written_with(self):
        names = (ROOT / "crates/yebisu-check/src/event.rs").read_text(encoding="utf-8")
        kinds = {json.loads(json.dumps(one))["k"] for one in good().events}
        for kind in kinds:
            variant = "".join(part.capitalize() for part in kind.split("_"))
            self.assertRegex(names, rf"(?m)^    {variant}\b", kind)


if __name__ == "__main__":
    unittest.main()
