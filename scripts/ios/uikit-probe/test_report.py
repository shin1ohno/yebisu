"""report.py and scenarios.py, without a Simulator: `python3 -I -B -m unittest discover -s scripts/ios/uikit-probe`."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import client  # noqa: E402
import report  # noqa: E402
import run  # noqa: E402
import scenarios  # noqa: E402


def trace(*events):
    """A JSONL file's text: each event is (name, fields)."""
    lines = []
    for number, (event, fields) in enumerate(events, 1):
        line = {"seq": number, "t": number * 10.0, "turn": number, "event": event, "in": [], "view": 1, "text": "",
                "marked": None, "marked_before": None}
        lines.append(json.dumps({**line, **fields}))
    return "\n".join(lines) + "\n"


def start(name="hid/E2.ja.return"):
    return [("scenario", {"name": name}),
            ("scenario.ready", {"mode": {"identifier": "ja_JP-Romaji@sw=QWERTY-Japanese;hw=Automatic"}})]


class PausesTests(unittest.TestCase):
    def test_a_pause_that_was_too_long_is_told(self):
        typer = client.HidTyper.__new__(client.HidTyper)
        typer.late = []
        self.assertEqual(typer.pauses(), "no pauses")
        typer.late = [130, 2, 1]
        self.assertEqual(typer.pauses(),
                         "3 pauses, too long by 2 ms in the middle, 130 ms at 95 %, 130 ms at worst")

    def test_a_pause_between_keys_is_no_key(self):
        self.assertEqual(run.Play.keys("sa,%160,return"), ["s", "a", "%160", "return"])
        self.assertEqual(client.HidTyper._events(["a", "%160"], []), ["down 4", "up 4", "sleep 160"])


class ReportTests(unittest.TestCase):
    def render(self, *events, **options):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "hid-1.jsonl"
            path.write_text(trace(*events), encoding="utf-8")
            return report.render([path], **options)

    def test_plain_latin_text_is_not_a_composition(self):
        text, found = self.render(*start(), ("insertText", {"string": "n", "text": "n"}))
        self.assertFalse(found["hid/E2.ja.return"]["composed"])
        self.assertIn("composed=NO", text)

    def test_marked_text_is_a_composition(self):
        text, found = self.render(*start(), ("setMarkedText", {"string": "に", "selected": [1, 0], "text": "に"}))
        self.assertTrue(found["hid/E2.ja.return"]["composed"])
        self.assertIn("composed=yes", text)

    def test_hangul_inserted_without_marked_text_is_a_composition(self):
        _, found = self.render(*start("hid/E2.ko.return"), ("insertText", {"string": "한", "text": "한"}))
        self.assertTrue(found["hid/E2.ko.return"]["composed"])

    def test_an_emptied_marked_text_alone_is_not_a_composition(self):
        _, found = self.render(*start(), ("setMarkedText", {"string": "", "selected": [0, 0]}))
        self.assertFalse(found["hid/E2.ja.return"]["composed"])

    def test_markers_show_only_when_asked_for(self):
        events = [*start(), ("marker", {"kind": "async", "of": "pressBegan 17"})]
        self.assertNotIn("pressBegan 17", self.render(*events)[0])
        self.assertIn("async of pressBegan 17", self.render(*events, markers=True)[0])


class ScenarioTests(unittest.TestCase):
    def test_every_name_is_used_once_per_phase(self):
        for listed in (scenarios.HARDWARE, scenarios.TYPEKEY, scenarios.touches(), scenarios.TOUCH_HANGUL,
                       scenarios.TOUCH_SYLLABLE, scenarios.TOUCH_DELETES):
            names = [name for name, _, _ in listed]
            self.assertEqual(len(names), len(set(names)))

    def test_every_step_is_a_known_key_or_command(self):
        for listed in (scenarios.HARDWARE, scenarios.TYPEKEY, scenarios.touches(), scenarios.TOUCH_HANGUL,
                       scenarios.TOUCH_SYLLABLE, scenarios.TOUCH_DELETES):
            for name, _, steps in listed:
                for word in steps.split():
                    with self.subTest(scenario=name, step=word):
                        if word.startswith("@"):
                            self.assertTrue(hasattr(run.Play, "do_" + word[1:].split(":")[0]))
                        else:
                            client.usage(word.lstrip("^+~!") or word)


if __name__ == "__main__":
    unittest.main()
