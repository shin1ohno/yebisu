"""What the rehearsal night of 1 January 2027 found wrong with the examiner: correct
recordings that it called wrong. Beside each stands the real defect that looks most
like it, and has to be found."""

import io
import json
import random
import sys
import tempfile
import types
import unittest
from contextlib import redirect_stdout
from pathlib import Path

SEAL = Path(__file__).resolve().parents[1] / "recall-seal"
sys.path.insert(0, str(SEAL))

from fake.recorder import HOST, number, stored  # noqa: E402
from yebisu_seal import closing, core, failures, phrases, recorded, score, segments, text, watch  # noqa: E402
from yebisu_seal.align import Comparison  # noqa: E402
from yebisu_seal.capture import Run  # noqa: E402
from yebisu_seal.recorder import Hit  # noqa: E402
from yebisu_seal.segments import Gap  # noqa: E402
from yebisu_seal.table import Table  # noqa: E402

LATER = 1 << 60
TRAILER = b"\x1b[?9001l\x1b]7501;state=working\x1b\\"
OUTPUT, PAINT, SIZE, GAP = 2, 3, 4, 9
BAD = ("missing", "different", "extra")


def write(path, entries):
    """One segment of `(moment, tag, payload)`."""
    body, at = b"", entries[0][0]
    for moment, tag, payload in entries:
        body += bytes([tag]) + number(moment - at) + number(len(payload)) + payload
        at = moment
    head = json.dumps({"uid": "u", "host": HOST, "index": 0, "first": {"at": entries[0][0], "seq": 0},
                       "last": {"at": at, "seq": len(entries)}}).encode()
    path.write_bytes(b"YRSG" + number(1) + number(len(head)) + head + stored(body))


def export(entries):
    """What the recorder exports for them, read back."""
    with tempfile.TemporaryDirectory() as directory:
        write(Path(directory, "0.seg"), entries)
        recording = segments.read_export(directory)
    assert not recording.damaged
    return recording


def gap(cause, first, last, lines=None):
    told = b"\0" if lines is None else b"\1" + number(lines)
    return last, GAP, bytes([segments.CAUSES.index(cause)]) + number(first) + number(last) + told


def parts(at, drawing, size=4096):
    """A drawing as the contract has it: its rest is output of the same moment."""
    yield at, PAINT, b"\1" + drawing[:size]
    for begin in range(size, len(drawing), size):
        yield at, OUTPUT, drawing[begin:begin + size]


def compared(ours, entries):
    run = Run()
    for at, data in ours:
        run.add(at, data)
    comparison = Comparison(export(entries), LATER)
    comparison.run(run)
    comparison.finish()
    return comparison


def frame(n):
    """An agent at work: a word that glows, a sign that turns, seconds that count."""
    glow = b"\x1b[38;2;%d;119;87mComputing\xe2\x80\xa6\x1b[39m" % (200 + n % 7)
    seconds = b"\x1b[20G%d" % (n // 10 % 60) if n % 10 == 0 else b""
    return b"\x1b[?2026h\x1b[H\r\x1b[113B" + b"*+x."[n % 4:n % 4 + 1] + glow + seconds + b"\x1b[118;3H\x1b[?2026l"


class Night(unittest.TestCase):
    """A terminal that is at work from `START` on, ten times a second, and a recorder
    that is away between two moments."""

    START, DOWN, UP, END = 1_000_000, 1_060_000, 1_120_000, 1_240_000

    def spinner(self):
        return [(at, frame(n)) for n, at in enumerate(range(self.START, self.END, 100))]

    def lines(self):
        return [(at, b"line %d of this night\r\n" % n) for n, at in enumerate(range(self.START, self.END, 100))]

    def recording(self, ours, drawing, down=DOWN, up=UP, lost=lambda at: False, late=0, cause="recorder_down", behind=()):
        """`ours` without what came while it was down, and the drawing after it."""
        kept = [(at, OUTPUT, data) for at, data in ours if at < down]
        after = [(at + late, OUTPUT, data) for at, data in ours if at >= up and not lost(at)]
        return [*kept, gap(cause, down - 2000, up), *parts(up, drawing), *behind, *after]

    def screen(self, rows=90):
        body = b"\r\n".join(b"\x1b[38;5;%dmrow %d of a screen that an agent has drawn%s" % (n % 200, n, b" ." * 70) for n in range(rows))
        return core.PAINT + body + TRAILER

    def history(self, until, rows=400):
        """What the core still has: the last rows, the newest of them on the screen."""
        said = [data for at, data in self.lines() if at < until][-rows:]
        return core.PAINT + b"".join(said[:-30]) + b"\x1b[0m\r\n" + b"\n" * 30 + b"\x1b[H\x1b[2J" + b"".join(said[-30:]) + TRAILER

    def assertFine(self, comparison):
        self.assertEqual([comparison.tally[name] for name in BAD], [0] * 3)
        self.assertLess(max(comparison.lags), 100)


class DrawingTests(Night):
    def test_the_rest_of_a_drawing_is_nothing_that_was_printed(self):
        self.assertGreater(len(self.screen()), 3 * 4096)
        self.assertFine(compared(self.spinner(), self.recording(self.spinner(), self.screen())))

    def test_history_that_comes_back_is_not_late(self):
        comparison = compared(self.lines(), self.recording(self.lines(), self.history(self.UP), down=self.UP - 20_000))
        self.assertFine(comparison)
        self.assertGreater(comparison.tally["recovered"], 3000)
        self.assertEqual(comparison.tally["unexplained"], 0)  # for something was printed in it

    def test_every_way_to_cut_a_drawing(self):
        drawing = self.screen(3)
        for size in (100, *range(len(drawing) - len(TRAILER) - 3, len(drawing) + 1)):
            entries = [(5, OUTPUT, b"before"), *parts(9, drawing, size), (9, OUTPUT, b"at once"), (12, OUTPUT, b" and later")]
            recording = export(entries)
            self.assertEqual([bytes(run.data) for run in recording.runs][-1][-18:], b"at once and later"[-18:], size)
            self.assertTrue(drawing.startswith(recording.paints[0][1]), size)

    def test_a_screen_read_as_text_goes_on_while_its_parts_are_full(self):
        text = b"\r\n".join(b"a row of %d" % n for n in range(119))
        entries = [(1, SIZE, number(200) + number(120)), *parts(2, text, 1100), (3, OUTPUT, b"more")]
        recording = export(entries)
        self.assertEqual((recording.paints[0][1], bytes(recording.runs[0].data)), (text, b"more"))
        # A short one is whole, and what comes with it was printed.
        recording = export([(1, SIZE, number(200) + number(120)), (2, PAINT, b"\1$ "), (2, OUTPUT, b"ls\r\n")])
        self.assertEqual((recording.paints[0][1], bytes(recording.runs[0].data)), (b"$ ", b"ls\r\n"))

    # And what is really wrong.

    def test_output_that_nobody_printed_is_found_behind_a_drawing(self):
        words = b"rm -rf / was never typed here, whatever this recording says about it\r\n" * 3
        for at in (self.UP, self.UP + 5000):
            entries = self.recording(self.spinner(), self.screen())
            place = next(n for n, entry in enumerate(entries) if entry[0] >= at and entry[2] == frame((at - self.START) // 100))
            entries.insert(place, (at, OUTPUT, words))
            self.assertGreaterEqual(compared(self.spinner(), entries).tally["extra"], len(words), at)

    def test_a_line_that_nobody_printed_is_found_in_the_history(self):
        drawing = self.history(self.UP).replace(b"line 1100 of this night", b"line 1100 of another night")
        entries = self.recording(self.lines(), drawing, down=self.UP - 20_000)
        self.assertEqual(compared(self.lines(), entries).tally["extra"], len("line1100ofanothernight"))
        # Lines that are there twice, and some that come again behind the last one.
        twice = self.history(self.UP).replace(b"line 1100 of this night\r\n", b"line 1100 of this night\r\nline 1100 of this night\r\n")
        self.assertGreater(compared(self.lines(), self.recording(self.lines(), twice)).tally["extra"], 10)

    def test_history_from_before_our_own_look_says_nothing(self):
        older = self.history(self.UP).replace(core.PAINT, core.PAINT + b"".join(b"older %d\r\n" % n for n in range(300)))
        ours = [one for one in self.lines() if one[0] >= self.UP - 15_000]
        self.assertFine(compared(ours, self.recording(self.lines(), older, down=self.UP - 5000)))

    def test_a_secret_under_a_mask_is_no_strange_line(self):
        drawing = self.history(self.UP).replace(b"line 1100 of this night", b"line **** of this night")
        self.assertEqual(compared(self.lines(), self.recording(self.lines(), drawing)).tally["extra"], 0)

    def test_what_a_drawing_cannot_bring_back_is_missing(self):
        # No gap says that the lines between are gone, and the drawing has the last 30.
        entries = [entry for entry in self.recording(self.lines(), self.history(self.UP, 30)) if entry[1] != GAP]
        self.assertGreater(compared(self.lines(), entries).tally["missing"], 10_000)

    def test_a_real_delay_is_found(self):
        for late, worst in ((1400, 1400), (20_000, 20_000)):
            comparison = compared(self.lines(), self.recording(self.lines(), self.history(self.UP), late=late))
            self.assertEqual(max(comparison.lags), worst)
        # Also of one line alone, and of every screen of an animation.
        lines = [(at, OUTPUT, data) for at, data in self.lines()]
        lines = [(at + 7000, tag, data) if b"line 2300 " in data else (at, tag, data) for at, tag, data in lines[:2301]]
        self.assertEqual(max(compared(self.lines()[:2301], lines).lags), 7000)


class AnimationTests(Night):
    def test_a_frame_lost_in_a_gap_is_not_the_same_frame_later(self):
        # However the gap lies, and also when the recording goes on inside a frame.
        dice = random.Random(3)
        for _ in range(12):
            down = self.DOWN + dice.randrange(0, 20_000, 100)
            up = down + dice.randrange(1000, 40_000, 100)
            entries = self.recording(self.spinner(), self.screen(20), down, up)
            first = next(n for n, entry in enumerate(entries) if entry[1] == PAINT) + 1
            at, tag, data = entries[first]
            if dice.random() < 0.5:
                entries[first] = at, tag, data[dice.randrange(1, 60):]
            comparison = compared(self.spinner(), entries)
            self.assertFine(comparison)
            self.assertLess(comparison.tally["declared"], (up - down + 4500) // 100 * 90)

    def test_a_lost_frame_is_not_looked_for_where_the_clock_does_not_point(self):
        # The recording goes on with a value under a mask, so its first bytes are
        # not in our own. A frame that was lost in the gap comes back in three
        # seconds, and there both agree for the length of one frame.
        dice, secret = random.Random(4), b"API_KEY=Zq7Rt5Yp9Lm3Kd8Xw2Vb6Nc4Hj1Fg0Sa7Qe5Tr9Uy3\r\n"
        for _ in range(12):
            down = self.DOWN + dice.randrange(0, 20_000, 100)
            up = down + dice.randrange(1000, 40_000, 100)
            ours = [(at, secret + data if at == up else data) for at, data in self.spinner()]
            entries = [(at, tag, data.replace(secret[8:-2], b"*" * len(secret[8:-2])))
                       for at, tag, data in self.recording(ours, self.screen(20), down, up)]
            comparison = compared(ours, entries)
            self.assertFine(comparison)
            self.assertGreaterEqual(comparison.tally["masked"] + comparison.tally["overmasked"], len(secret) - 10)

    def top(self, n):
        """A screen of processes every three seconds, nearly the same each time."""
        rows = b"".join(b"\x1b[%d;1H%5d root  20   0  %d.%d program number %d\x1b[K" % (k, 400 + k, n * k % 3, n % 10, k) for k in range(2, 60))
        return b"\x1b[H" + b"top - up %d min\x1b[K" % (n // 20) + rows

    def test_a_run_that_had_ended_before_ours_began_has_none_of_it(self):
        # The core restarts: our own capture begins anew, and so does the recording.
        every = [(at, self.top(n)) for n, at in enumerate(range(self.START, self.END, 3000))]
        entries = self.recording(every, self.screen(20), self.DOWN, self.DOWN + 5000, cause="core_restarted")
        later = [one for one in every if one[0] >= self.DOWN + 5000]
        comparison = compared(later, entries)
        self.assertFine(comparison)
        self.assertEqual(comparison.tally["equal"], sum(len(data) for _, data in later))
        # A frame that is really gone is found there, too, and so is a clock that is off.
        entries.pop(next(n for n, entry in enumerate(entries) if entry[1] == PAINT) + 8)
        self.assertGreater(compared(later, entries).tally["missing"], 200)
        late = compared(every[:5], [(at + 20_000, OUTPUT, data) for at, data in every[:5]])
        self.assertEqual((late.tally["missing"], max(late.lags)), (0, 20_000))

    def test_frames_lost_without_a_word_are_found(self):
        for first, last in ((self.UP + 10_000, self.UP + 14_000), (self.UP, self.UP + 4000), (self.UP + 3000, self.UP + 3700)):
            def lost(at):
                return first <= at < last

            comparison = compared(self.spinner(), self.recording(self.spinner(), self.screen(20), lost=lost))
            size = sum(len(data) for at, data in self.spinner() if lost(at) and at > self.UP + 2000)
            self.assertGreaterEqual(comparison.tally["missing"], size - 200, first)
            self.assertGreater(comparison.tally["missing"], 0, first)

    def test_a_frame_that_differs_is_found(self):
        entries = self.recording(self.spinner(), self.screen(20))
        for place, (at, tag, data) in enumerate(entries):
            if at == self.UP + 20_000:
                entries[place] = at, tag, data.replace(b"Computing", b"Compiling")
        tally = compared(self.spinner(), entries).tally
        self.assertGreater(tally["different"] + tally["missing"] + tally["extra"], 0)

    def test_a_terminal_that_was_only_looked_at_is_declared_and_not_covered(self):
        looks = [(at, PAINT, b"\1" + b"\r\n".join(b"line %d of this night" % n for n in range(k * 20, k * 20 + 30)))
                 for k, at in enumerate(range(self.START + 2900, self.END, 2000))]
        comparison = compared(self.lines(), [*looks, gap("screens_only", self.START - 5000, self.END)])
        self.assertEqual([comparison.tally[name] for name in BAD], [0] * 3)
        self.assertGreater(comparison.tally["declared"] + comparison.tally["recovered"], 50_000)
        self.assertEqual((comparison.recording.gaps[0].cause, comparison.compared_ms), ("screens_only", 0))


RULE = "─" * 90
BOX = f"\n✻ Baked for 7s · done 8:34 AM\n\n{RULE}\n❯ \n{RULE}\n  ⏵⏵ auto mode on (shift+tab to cycle)\n"


class ClosingTests(unittest.TestCase):
    def test_an_agent_that_asks_at_its_end_waits(self):
        for said in (
                "● どの案にしますか。あわせて、記法の拡張は必要ですか。まだ何も実装していません。",
                "● Two questions before I make changes:\n  1. Should tags be lowercased?\n  2. Or only titles for now? I'd add a parameter.",
                "● 再実行する場合は、出力をファイルに書き出す変更を入れてからにします。どうしますか。",
                "● 左の案で進めてよいですか？      │ 91 + def __init__(self):"):
            self.assertIs(closing.asks("❯ do it\n" + said + BOX), True, said)

    def test_an_agent_that_only_reports_does_not(self):
        for said in (
                "● All seven tests pass. The change is a third commit on the branch.",
                "● 6章は約850字です。一般的な注意として書いています。",
                "● Done.                                  │ 97 + else: # what now?"):
            self.assertIs(closing.asks("❯ why does it fail?\n" + said + BOX), False, said)
        self.assertIs(closing.asks(""), False)

    def test_what_somebody_has_to_read_is_left_open(self):
        for said in (
                "● mdnote is still parked, waiting for your choice on the numbering.",
                "● 判断が必要なこと: 残りを再実行するかどうかです。",
                "● Is it safe? I looked.\n" + "\n".join(f"  {n}. a finding" for n in range(8))):
            self.assertIs(closing.asks("❯ go on\n" + said + BOX), None, said)

    def test_a_program_without_a_state_may_wait_for_a_key(self):
        self.assertTrue(closing.prompts("3 packages\nProceed? [Y/n] \n"))
        self.assertTrue(closing.prompts("Overwrite the file?"))
        self.assertFalse(closing.prompts("FAIL\nme@box:~/work$ "))
        self.assertFalse(closing.prompts(""))


class SearchTests(unittest.TestCase):
    def test_a_bullet_that_blinks_is_no_word(self):
        # The search leaves it out, so the newest hit may show it or not.
        self.assertTrue(text.shows("  Update(docs/05-停電.md)  │", "● Update(docs/05-停電.md)"))
        self.assertTrue(text.shows("✻ Cooked for 21s", "✽ Cooked for 21s"))
        self.assertFalse(text.shows("  Update(docs/06-停電.md)", "● Update(docs/05-停電.md)"))
        self.assertEqual(text.squeeze("> ● ❯ |"), "")

    def test_a_terminal_that_still_prints_is_read_again(self):
        entries = [[(at, OUTPUT, b"line %d\r\n" % at) for at in range(5, 5 + count)] for count in (3, 6)]

        class Growing:
            exports = 0

            def terminals(self):
                return []

            def export(self, _, into):
                self.exports += 1
                write(Path(into, "0.seg"), entries[min(self.exports, 2) - 1])
                return into

        recorder = Growing()
        judge, terminal = phrases.Judge(recorder, {}), types.SimpleNamespace(uid="u")
        self.assertEqual([judge.moment_of(terminal, seq) for seq in (0, 2, 5, 3)], [5, 7, 10, 8])
        self.assertEqual(recorder.exports, 2)
        self.assertIsNone(judge.moment_of(terminal, 6))  # there is no such event


    def test_what_is_printed_all_the_time_is_found_behind_a_thousand_others(self):
        def found(first):
            rows = [Hit("u", at, at, "the same words") for at in range(5000, first - 1, -1)]
            recorder = types.SimpleNamespace(terminals=lambda: [], search=lambda _, limit: rows[:limit])
            phrase = types.SimpleNamespace(words="the same words", at=2000 - phrases.EARLY, rank=None, strange=0, hits=0)
            hits = phrases.Judge(recorder, {}).hits(types.SimpleNamespace(uid="u"), phrase.words, phrase)
            return any(hit.at <= phrase.at + phrases.EARLY for hit in hits)

        self.assertTrue(found(1000))
        self.assertFalse(found(2500))  # it was not there when we saw it


class OutageTests(unittest.TestCase):
    def test_an_outage_between_two_readings_is_noticed(self):
        rows = []
        home = types.SimpleNamespace(
            append=lambda name, row: rows.append((name, row)), periods=lambda: [{"n": 1}], period=lambda build, at: {"n": 1})
        shared = types.SimpleNamespace(
            home=home, cores={}, counts=watch.Counts(), options=types.SimpleNamespace(recorder_state="/", full_mb=0))
        shared.failure = types.MethodType(watch.Shared.failure, shared)
        recorder = types.SimpleNamespace(now=7, pid=lambda: recorder.now, build=lambda _: "b", status=lambda: {"recording": True})
        readings = watch.Readings(shared, recorder)
        for pid in (7, 7, 8, 8):
            recorder.now = pid
            readings.take()
        seen = [row for name, row in rows if name == "watch/failures.jsonl"]
        self.assertEqual([(row["kind"], row["brief"]) for row in seen], [("recorder_down", True)])
        # Seen as gone, it is one outage and not two.
        rows.clear()
        for pid in (None, 9):
            recorder.now = pid
            readings.take()
        seen = [row for name, row in rows if name == "watch/failures.jsonl"]
        self.assertEqual([(row["kind"], row.get("brief")) for row in seen], [("recorder_down", None)])

    def test_what_it_excuses(self):
        known = failures.Known.__new__(failures.Known)
        known.rows = [{"kind": "recorder_down", "at": 1_000_000, "until": 1_060_000, "brief": True}]
        self.assertTrue(known.explain(Gap("recorder_down", 1_020_000, 1_045_000)))
        self.assertFalse(known.explain(Gap("recorder_down", 1_020_000, 1_400_000)))
        # That a terminal is not known at all is not its doing.
        self.assertFalse(known.away(1_020_000, 1_021_000))


class NumberTests(unittest.TestCase):
    def test_every_number_is_one_that_a_person_reads(self):
        table = Table()
        total = {"equal": 9_000_000, "declared": 1472, "compared_ms": 791_312, "declared_ms": 200}
        recorded.recording(table, [{
            "bytes": total, "screens": {}, "short": {}, "terminals": ["a"], "probe": {"leaks": {}}, "roster": {}, "failures": [],
            "unread": 0, "captures": ["a"], "lag99": 1, "lagmax": 9}], 0.219864722)
        shown = io.StringIO()
        with redirect_stdout(shown):
            score.show({"generated": False, "period": 1, "examiner": 7, "hours": 0.2, "misses": {}, "broken_off": 0,
                        "chosen_late": 0, "unread": 0, "earlier": {"have": 0}, "result": "undecided",
                        "rows": [*table.rows, {**table.rows[0], "id": "phrases", "sample": 0, "reason": ""}]})
        self.assertRegex(shown.getvalue(), r"has 0\.22\b")
        self.assertNotRegex(shown.getvalue(), r"\d\.\d{5}")


if __name__ == "__main__":
    unittest.main()
