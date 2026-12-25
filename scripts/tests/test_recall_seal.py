"""The parts of the night recorder's examiner that need no recording."""

import base64
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import tempfile
import unittest

SEAL = Path(__file__).resolve().parents[1] / "recall-seal"
sys.path.insert(0, str(SEAL))

from fake import recorder as fake  # noqa: E402
from yebisu_seal import capture, core, examiner, ledger, recorded, say, segments, stats, text  # noqa: E402
from yebisu_seal.hidden import Secrets  # noqa: E402
from yebisu_seal.home import Home, day_end, day_of, night_bounds  # noqa: E402
from yebisu_seal.zstd import ZstdError, decompress  # noqa: E402


class StatsTests(unittest.TestCase):
    def test_exact_intervals_agree_with_published_values(self):
        # Clopper-Pearson, 95 %: 0 of 10 misses, 5 of 10, 1 of 100.
        for right, n, low, high in ((10, 10, 0.6915, 1.0), (5, 10, 0.1871, 0.8129), (99, 100, 0.9455, 0.9997)):
            got = stats.share(right, n)
            self.assertAlmostEqual(got[0], low, 4)
            self.assertAlmostEqual(got[1], high, 4)

    def test_the_sample_for_a_claim(self):
        self.assertEqual(stats.needed(0.999), 3688)
        self.assertEqual(stats.needed(0.95), 72)
        self.assertLess(stats.share(3687, 3687)[0], 0.999)
        with_one_miss = stats.needed(0.999, 1)
        self.assertGreaterEqual(stats.share(with_one_miss - 1, with_one_miss)[0], 0.999)
        self.assertLess(stats.share(with_one_miss - 2, with_one_miss - 1)[0], 0.999)

    def test_the_mean_uses_students_distribution(self):
        middle, low, high = stats.mean([1.0, 2.0, 3.0, 4.0, 5.0])
        self.assertAlmostEqual(middle, 3.0)
        self.assertAlmostEqual(high - middle, 2.7764 * (2.5 / 5) ** 0.5, 3)
        self.assertAlmostEqual(low + high, 6.0)

    def test_no_event_still_leaves_a_rate_that_cannot_be_excluded(self):
        low, high = recorded.rate(0, 168)
        self.assertEqual(low, 0)
        self.assertAlmostEqual(high, 3.689, 3)


class ZstdTests(unittest.TestCase):
    def test_frames_of_the_real_library(self):
        for case in json.loads((SEAL / "fake" / "zstd_frames.json").read_bytes()):
            with self.subTest(case["name"]):
                out = decompress(base64.b64decode(case["frame"]), 1 << 20)
                self.assertEqual((len(out), hashlib.sha256(out).hexdigest()), (case["size"], case["sha256"]))

    def test_damaged_frames_are_refused_and_never_grow(self):
        frames = [base64.b64decode(case["frame"]) for case in json.loads((SEAL / "fake" / "zstd_frames.json").read_bytes())]
        dice, refused = random.Random(3), 0
        for _ in range(400):
            data = bytearray(dice.choice(frames[2:7]))
            data[dice.randrange(len(data))] = dice.randrange(256)
            try:
                self.assertLessEqual(len(decompress(data[:dice.randrange(1, len(data) + 1)], 1 << 18)), 1 << 18)
            except ZstdError:
                refused += 1
        self.assertGreater(refused, 100)

    def test_the_limit_holds(self):
        with self.assertRaises(ZstdError):
            decompress(fake.stored(b"x" * 1000), 999)


class TextTests(unittest.TestCase):
    def test_a_phrase_is_found_across_a_break_and_a_frame(self):
        self.assertTrue(text.shows("│ 記録の検索が端\n│ 末で失敗しました", "検索が端末で失敗"))
        self.assertFalse(text.shows("記録の検索", "検索が端末"))

    def test_a_masked_phrase_needs_its_surroundings(self):
        true = "export GITHUB_TOKEN=abcdefghijkl and the build went on"
        places = text.hidden_at(true.replace("abcdefghijkl", "*" * 12), true, "TOKEN=abcdefghijkl")
        self.assertEqual("".join(true[place] for place in places), "abcdefghijkl")
        self.assertIsNone(text.hidden_at("*" * 60, true, "TOKEN=abcdefghijkl"))
        self.assertIsNone(text.hidden_at("nothing of the kind", true, "TOKEN=abcdefghijkl"))

    def verdict(self, shown, true, cols=30):
        return text.same_screen(shown, true, cols, Secrets())[0]

    def test_a_screen_needs_every_row_on_its_place(self):
        true = "first row\n" + "x" * 30 + "\n" + "x" * 5 + "\n\nTOKEN=abcdefgh1234\nlast row\n\n"
        joined = true.replace("x\nx", "xx", 1)  # a full row and the next one as one line
        self.assertEqual((self.verdict(true, true), self.verdict(joined, true)), ("equal", "equal"))
        self.assertEqual(self.verdict(true.replace("abcdefgh1234", "*" * 12), true), "masked")
        # A few characters may hide something we do not know. They are counted.
        self.assertEqual(text.same_screen(true.replace("first", "f****"), true, 30, Secrets()), ("masked", 4, 68))
        for wrong in ("last row", "\n" + true, true.replace("last", "lost"),
                      true.replace("first row", ""), true.replace("\n\n", "\n", 1), "".join("*" if c.strip() else c for c in true)):
            self.assertEqual(self.verdict(wrong, true), "different", wrong)
        self.assertEqual((self.verdict("\n\n", true), self.verdict("", ""), self.verdict("text", "")), ("blank", "equal", "different"))

    def test_phrases_of_every_kind_are_on_the_screen(self):
        lines = ["記録の検索が端末で失敗しましたので夜間の作業をもう一度確認してください" * 2,
                 "  the recorder declared a missing stretch and the supervisor", "  restarted the nightly worker again"]
        kinds, dice = set(), random.Random(1)
        for _ in range(60):
            for kind, phrase in text.phrases_of(lines, 60, False, dice):
                kinds.add(kind)
                self.assertTrue(text.shows("\n".join(lines), phrase), phrase)
                self.assertTrue(text.is_phrase(phrase))
        self.assertEqual(kinds, {"wrapped", "broken", "plain"})

    def test_a_line_that_moves_the_cursor_is_not_plain(self):
        self.assertEqual(text.plain_line("\x1b[31m赤い\x1b[0m行\r".encode()), "赤い行")
        self.assertIsNone(text.plain_line(b"\x1b[2Kgone"))


class CaptureTests(unittest.TestCase):
    def test_a_file_without_an_end_gives_what_was_flushed(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory, "c")
            writer = capture.Writer(os.open(path, os.O_WRONLY | os.O_CREAT), {"k": "a"})
            writer.data(1000, core.PAINT + b"old\x1b[?9001l\x1b]7501;state=idle\x1b\\first")
            writer.data(1500, b" second" + core.PAINT + b"again\x1b[?9001h" + b"third")
            writer.flush(9000)
            writer.data(9500, b"never flushed")
            writer.out.close()
            read = capture.read(path)
            with open(path, "ab") as torn:
                torn.write(b"\x40\0\0\0half a piece")
            self.assertEqual(capture.read(path).bytes, read.bytes)
        self.assertEqual([bytes(run.data) for run in read.runs], [b"first second", b"third"])
        self.assertEqual((read.runs[0].moment(0), read.runs[0].moment(7), read.end), (1000, 1500, ""))

    def test_a_program_that_shows_a_drawing_does_not_cut_a_run(self):
        whole = capture.Run()
        whole.add(1, core.PAINT + b"\x1b[?9001l")
        whole.add(2, b"cat of a recording: " + core.PAINT + b"tail")
        self.assertEqual(len(capture.split(whole, capture.drawings(whole))), 1)

    def test_a_drawing_that_we_cannot_read_is_an_error_of_ours(self):
        for data, known, runs in ((b"\x1b[!p\x1b[?9999l a newer drawing" + b"x" * 9000, False, 0), (core.PAINT + b"\x1b[?9001l", True, 0),
                                  (b"\x18" + core.PAINT + b"row\x1b[?9001houtput", True, 1)):
            with tempfile.TemporaryDirectory() as directory:
                path = Path(directory, "c")
                writer = capture.Writer(os.open(path, os.O_WRONLY | os.O_CREAT), {"k": "a"})
                writer.data(1, data)
                writer.close(2, "ended")
                read = capture.read(path)
            self.assertEqual((read.known, len(read.runs)), (known, runs))


class SegmentTests(unittest.TestCase):
    def test_segments_of_the_real_builder(self):
        given = json.loads((SEAL / "fake" / "segments.json").read_bytes())["segments"]
        with tempfile.TemporaryDirectory() as directory:
            for index, data in enumerate(given):
                Path(directory, f"{index}.seg").write_bytes(base64.b64decode(data))
            read = segments.read_export(directory)
            Path(directory, "0.seg").unlink()
            self.assertEqual(segments.read_export(directory).damaged, 0)  # retention took the first
        written = b"".join(f"行 {n} の出力です: the quick brown {n * 7919 % 1000}\r\n".encode() for n in range(1, 6001))
        self.assertEqual(b"".join(bytes(run.data) for run in read.runs), written)
        self.assertEqual((read.damaged, len(read.runs), [gap.cause for gap in read.gaps]), (0, 2, ["link_lost"]))
        self.assertEqual([paint for _, paint in read.paints], [b"attached"])

    def test_a_segment_that_is_missing_in_the_middle_is_damage(self):
        given = json.loads((SEAL / "fake" / "segments.json").read_bytes())["segments"]
        with tempfile.TemporaryDirectory() as directory:
            for name in ("0", "1"):  # the same one twice, so the second does not follow
                Path(directory, name).write_bytes(base64.b64decode(given[0]))
            self.assertEqual(segments.read_export(directory).damaged, 1)

    def test_hostile_files_are_counted_as_damage(self):
        with tempfile.TemporaryDirectory() as directory:
            for index, data in enumerate((b"YRSG", b"YRSG\x01\xff\xff\xff\xff\xff\x7f", b"YRSG\x01\x02{}" + b"\0" * 9,
                                          b"YRSG" + b"\xff" * 40, b"no segment at all")):
                Path(directory, f"{index}.seg").write_bytes(data)
            self.assertEqual(segments.read_export(directory).damaged, 4)


class HomeTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def test_the_directory_must_be_private(self):
        Home(str(self.root / "mine"))
        self.assertEqual(os.stat(self.root / "mine").st_mode & 0o777, 0o700)
        os.chmod(self.root / "mine", 0o750)
        with self.assertRaises(say.Refusal):
            Home(str(self.root / "mine"))
        with self.assertRaises(say.Refusal):
            Home("")

    def test_a_torn_line_is_passed_over(self):
        home = Home(str(self.root / "mine"))
        home.append("log", {"a": 1})
        with open(home.path / "log", "ab") as out:
            out.write(b'{"a": ')
        self.assertEqual(list(home.rows("log")), [{"a": 1}])

    def test_another_build_of_the_recorder_starts_another_period(self):
        home = Home(str(self.root / "mine"))
        self.assertEqual([home.period(build, at)["n"] for build, at in (("a", 1), ("a", 2), ("b", 3), ("a", 4))], [1, 1, 2, 3])
        # While it is not running nobody knows, so nothing changes.
        self.assertEqual(home.period(None, 5)["n"], 3)

    def test_a_day_holds_a_night_in_one_piece(self):
        first, last = night_bounds("2026-03-01", "22:00", "07:00")
        self.assertEqual(last - first, 9 * 3_600_000)
        self.assertEqual({day_of(first), day_of(last)}, {"2026-03-01"})
        self.assertGreater(day_end("2026-03-01"), last)

    def test_generated_data_cannot_be_added_to_real_data(self):
        home = Home(str(self.root / "mine"))
        home.append("watch/screens.jsonl", {})
        with self.assertRaises(say.Refusal):
            home.mark_generated()


class SayTests(unittest.TestCase):
    def test_only_numbers_and_known_words_get_out(self):
        with self.assertRaises(say.NotAScore):
            say.say("miss", reason="a line from a terminal", count=1)
        for value in ({"reason": "secret"}, {"secret": 1}, [["x"]]):
            with self.assertRaises(say.NotAScore):
                say.checked(value)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            say.say("miss", reason="wrong moment", count=2)
        self.assertEqual(out.getvalue(), "  wrong moment: 2\n")

    def test_an_error_does_not_quote_what_caused_it(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Home(directory + "/mine")
            home.mark_generated()
            home.put("nights.json", ["private words"])
            home.append("periods.jsonl", {"n": 1, "build": "a", "examiner": examiner.digest(), "from": 0})
            environment = {name: value for name, value in os.environ.items() if not name.startswith(("HC_", "HERDR_"))}
            done = subprocess.run([sys.executable, "-I", "-B", str(SEAL), "--recorder", "true", "ask"], env=environment,
                                  input=f"{home.path}\n", capture_output=True, text=True, check=False)
        self.assertEqual(done.returncode, 70)
        self.assertNotIn("private", done.stdout + done.stderr)
        self.assertNotIn(directory, done.stdout + done.stderr)

    def test_a_recorded_terminal_is_refused(self):
        done = subprocess.run([sys.executable, "-I", "-B", str(SEAL), "score"], env=dict(os.environ, HC_TERMINAL_ID="t1"),
                              capture_output=True, text=True, check=False)
        self.assertEqual((done.returncode, done.stdout), (2, ""))
        self.assertIn("being recorded", done.stderr)


class LedgerTests(unittest.TestCase):
    def read(self, value, given=None):
        with tempfile.TemporaryDirectory() as directory:
            Path(directory, "tasks.json").write_text(json.dumps(value), encoding="utf-8")
            return ledger.read(directory, given)

    def test_the_schema_is_found_and_reported(self):
        found = self.read({"tasks": [
            {"title": "a", "status": "done", "updated_at": "2026-03-01T23:00:00Z"},
            {"title": "b", "status": "blocked", "updated_at": 1772406000},
            {"title": "c", "status": "someday", "updated_at": 1772406000},
            {"title": "d", "status": "failed", "updated_at": "yesterday"}]})
        self.assertEqual(found.fields, {"title": "title", "state": "status", "time": "updated_at"})
        self.assertEqual([(task.title, task.state) for task in found.tasks], [("a", "finished"), ("b", "waits")])
        self.assertEqual((found.unknown, found.untimed), (1, 1))

    def test_an_unknown_schema_is_refused_and_can_be_named(self):
        value = [{"what": "a", "how": "done", "when": 1772406000}]
        with self.assertRaises(say.Refusal):
            self.read(value)
        self.assertEqual(len(self.read(value, "title=what,state=how,time=when").tasks), 1)


class SizeRuleTests(unittest.TestCase):
    def test_after_a_restart_an_old_core_gets_a_viewer_that_moves_nothing(self):
        plain = (200, 120)
        record = {"cols": 100, "rows": 30, "created_ms": 1000}
        guest = {"observe": False, "resumed": True}
        self.assertEqual(core.seat(record, 2000, "0.1.13", plain), {**guest, "cols": 0, "rows": 0})
        self.assertEqual(core.seat(record, 2000, "0.1.20", plain), {**guest, "cols": 100, "rows": 30})
        for harmless in (core.seat(record, 500, "0.1.13", plain), core.seat(record, 2000, "0.1.23", plain),
                         core.seat({**record, "cols": 200, "rows": 120}, 2000, "0.1.13", plain)):
            self.assertEqual(harmless, core.OBSERVER)


if __name__ == "__main__":
    unittest.main()
