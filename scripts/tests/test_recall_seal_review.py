"""Recorders that once passed and must not, and a faithful one that once failed.

Every case here was found by somebody who tried to fool the examiner."""

import contextlib
import io
from pathlib import Path
import random
import sys
import tempfile
import unittest

SEAL = Path(__file__).resolve().parents[1] / "recall-seal"
sys.path.insert(0, str(SEAL))

from fake.recorder import Fake, mask  # noqa: E402
from fake.world import InProcess, World  # noqa: E402
from yebisu_seal import compare, failures, phrases, recorded, score, stats  # noqa: E402
from yebisu_seal.align import Comparison  # noqa: E402
from yebisu_seal.capture import Run  # noqa: E402
from yebisu_seal.cli import parser  # noqa: E402
from yebisu_seal.recorder import Hit  # noqa: E402
from yebisu_seal.segments import Gap, Recording  # noqa: E402
from yebisu_seal.table import Table  # noqa: E402
from yebisu_seal.watch import watched_hours  # noqa: E402

LATER = 1 << 60


def quiet(step, *arguments):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        step(*arguments)
    return out.getvalue()


def output(pieces):
    run = Run()
    for at, data in pieces:
        run.add(at, data)
    return run


def compared(ours, recording):
    comparison = Comparison(recording, LATER)
    comparison.run(ours)
    comparison.finish()
    return comparison


class DefectTests(unittest.TestCase):
    """Whole recorders with one defect, against the whole examiner."""

    def judged(self, *defects, terminals=6, scenes=8, change=lambda world: None, more=()):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "state").mkdir()
            world = World(root / "home", str(root / "state"), terminals=terminals, scenes=scenes)
            change(world)
            recorder = InProcess(Fake(root / "state", defects))
            options = parser().parse_args(["--core-state", "/none", "score", "--jobs", "1", *more])
            self.out = quiet(phrases.run, world.home, recorder, options) + quiet(compare.run, world.home, recorder, options)
            result = score.score(world.home)
            self.reviewed = self.review(world.home) if "overmask" in defects else 0
        self.misses = {reason: count for reason, count in result["misses"].items() if count}
        return {row["id"]: row for row in result["rows"]}

    def review(self, home):
        """The owner says of every phrase under a strange mask that it was a secret."""
        shown, options = [], parser().parse_args(["review"])
        options.answer = lambda words: shown.append(words) or "y"
        before = score.score(home)["misses"]["overmasked"]
        quiet(phrases.review, home, None, options)
        self.assertEqual((len(shown), score.score(home)["misses"]["overmasked"]), (before, 0))
        quiet(phrases.review, home, None, options)  # and is asked only once
        self.assertEqual(len(shown), before)
        return len(shown)

    def failed(self, *defects, **more):
        return {name for name, row in self.judged(*defects, **more).items() if row["would_be"] == "fail"}

    def test_one_gap_over_the_whole_night_is_no_excuse(self):
        failed = self.failed("gap_everywhere")
        self.assertLessEqual({"declared", "declared_bytes"}, failed)
        self.assertGreater(self.judged("gap_everywhere")["declared"]["value"], 90)

    def test_a_pause_that_the_owner_does_not_know_of_is_no_excuse(self):
        def named(world):
            for actor in world.actors:
                world.home.append("watch/terminals.jsonl", {
                    "k": actor.key, "core": world.core, "address": actor.address, "own": None, "name": "quiet", "state": "live",
                    "at": actor.created, "created_ms": actor.created, "cols": actor.cols, "rows": actor.rows})

        table = self.judged("gap_paused", change=named)
        self.assertEqual({table[name]["would_be"] for name in ("declared", "declared_bytes")}, {"fail"})
        table = self.judged("gap_paused", change=named, more=("--left-out", "quiet"))
        self.assertNotIn("fail", {table[name]["would_be"] for name in ("gaps", "declared", "declared_bytes", "screens")})
        self.assertGreater(table["explained"]["value"], 1)  # and still everybody can see it

    def test_a_tiny_gap_excuses_only_what_lies_in_it(self):
        self.assertLessEqual({"gaps", "declared_bytes", "probe"}, self.failed("gap_tiny"))

    def test_a_gap_that_nothing_explains_forbids_a_pass(self):
        def otherwise_perfect(world):
            world.everything_else()

        row = self.judged("gap_false", change=otherwise_perfect)["gaps"]
        self.assertEqual((row["would_be"], row["reason"]), ("not enough data", "unexplained"))

    def test_a_recorder_that_does_not_know_a_terminal_fails(self):
        def more(world):
            for number in range(40):
                world.home.append("watch/terminals.jsonl", {
                    "k": f"short{number}", "core": "c0", "address": f"s{number}", "own": None, "name": f"short {number}",
                    "state": "finished", "exit_code": 1, "at": world.start, "created_ms": world.start + number,
                    "finished_ms": world.start + number + 50, "cwd": "/private/x" if number < 10 else "/work"})

        table = self.judged(change=more)
        self.assertEqual((table["roster"]["would_be"], table["roster"]["value"]), ("fail", 40))
        self.assertEqual((table["gaps"]["would_be"], table["gaps"]["reason"]), ("fail", "absent"))
        self.assertIn("does not know 40", self.out)

    def test_what_the_owner_leaves_out_is_not_missing(self):
        row = {"name": "secret-1", "cwd": "/home/me/private/deep", "session": "main", "labels": {"client": "acme"}}
        for pattern in ("secret-*", "/home/me/private", "client=acme", "client", "main"):
            self.assertTrue(compare.left_out(row, [pattern]), pattern)
        for pattern in ("secret", "/home/me/priv", "client=other", "other"):
            self.assertFalse(compare.left_out(row, [pattern]), pattern)

    def test_short_programs_have_to_be_there(self):
        self.assertLessEqual({"short", "roster", "gaps"}, self.failed("forgets"))

    def test_output_stored_twice_fails(self):
        table = self.judged("twice")
        self.assertEqual(table["extra"]["would_be"], "fail")
        self.assertGreater(table["extra"]["value"], 1000)

    def test_a_clock_that_is_late_fails(self):
        table = self.judged("late")
        self.assertEqual((table["moment"]["would_be"], table["moment"]["value"]), ("fail", 1400))
        self.assertLessEqual({"moment", "screens"}, self.failed("very_late"))

    def test_a_hit_with_the_wrong_moment_is_a_miss(self):
        self.judged("hour_off")
        self.assertEqual(set(self.misses), {"wrong moment"})

    def test_a_search_that_returns_anything_fails(self):
        table = self.judged("noise")
        self.assertEqual(table["strange"]["would_be"], "fail")
        self.assertGreaterEqual(table["strange"]["value"], 900)
        self.assertEqual(table["first"]["value"], 0)

    def test_an_export_that_is_refused_is_a_loss(self):
        table = self.judged("refuse")
        self.assertEqual((table["gaps"]["would_be"], table["gaps"]["reason"]), ("fail", "refused"))

    def test_screens_without_their_rows_or_letters_fail(self):
        for defect in ("stars", "last_row", "blank"):
            with self.subTest(defect):
                self.assertIn("screens", self.failed(defect, terminals=3))

    def test_a_mask_without_a_secret_is_a_miss(self):
        table = self.judged("overmask", scenes=16)
        self.assertEqual({table[name]["would_be"] for name in ("overmasked", "screens_masked")}, {"fail"})
        self.assertGreater(self.reviewed, 0)
        self.assertGreater(self.misses["overmasked"], 0)
        self.assertEqual(table["masked"]["value"], 0)


class AlignmentTests(unittest.TestCase):
    def test_only_what_lies_in_a_gap_is_declared(self):
        # An hour of output is gone, and one line in one millisecond is declared.
        ours = output((1000 * n, b"line %d of an hour of work\r\n" % n) for n in range(3600))
        tally = compared(ours, Recording(gaps=[Gap("link_lost", 1_800_000, 1_800_001, 1)], last=3_600_000)).tally
        self.assertLess(tally["declared"], 200)
        self.assertGreater(tally["missing"], 100_000)
        self.assertGreaterEqual(tally["stretches"], 1)

    def test_a_gap_that_says_how_much_is_missing_has_to_be_right(self):
        ours = output((n, b"line %d of a burst\r\n" % n) for n in range(1000))
        for lines, understated in ((1000, 0), (None, 0), (3, 997)):
            tally = compared(ours, Recording(gaps=[Gap("fell_behind", 0, 1000, lines)], last=1000)).tally
            self.assertEqual((tally["understated"], tally["stretches"]), (understated, int(bool(understated))))

    def test_lost_lines_are_recovered_only_in_order_as_often_and_soon(self):
        def tally(paint, at=600, lines=b"test ... ok\r\n" * 500):
            ours = output((1000 + n, line + b"\n") for n, line in enumerate(lines.split(b"\n")[:-1]))
            return compared(ours, Recording(paints=[(at, paint)], last=LATER)).tally

        self.assertEqual(tally(b"\x1b[Htest ... ok\r\n", 1500)["missing"], 6500)
        self.assertEqual(tally(b"\x1b[H" + b"test ... ok\r\n" * 500, 1500)["recovered"], 6500)
        self.assertEqual(tally(b"\x1b[H" + b"test ... ok\r\n" * 500, 9 * 86_400_000)["missing"], 6500)
        self.assertEqual(tally(b"second\r\nfirst\r\n", 1010, b"first\r\nsecond\r\n")["recovered"], 0)
        # It moved the cursor, so nobody can say that the drawing shows it.
        self.assertEqual(tally(b"first\r\n", 1010, b"\x1b[5;1Hfirst\r\n")["recovered"], 0)

    FRAMES = "⠋⠙⠹⠸⠼⠴"
    STREAMS = {
        "spinner": lambda n: b"\r\x1b[2K" + "⠋⠙⠹⠸⠼⠴"[n % 6].encode() + b" Working (esc to interrupt)",
        "clock": lambda n: b"\x1b[H\x1b[2J" + b"\r\n".join(b"row %d stays" % k for k in range(20)) + b"\r\n%d" % (n // 10),
        "same": lambda n: b"ok\r\n",
        "lines": lambda n: b"line %d\r\n" % n,
    }

    def recorded(self, kind, dice, jitter=0, silent=False):
        """Our stream, and a recording that has all of it but one stretch."""
        stream, hole = self.STREAMS[kind], dice.randrange(100, 300)
        end, runs, kept, ours = hole + dice.randrange(20, 60), [], [], []
        for n in range(500):
            at = 100 * n
            ours.append((at, stream(n)))
            if hole <= n < end:
                continue
            if n == end and not silent:
                runs.append(output(kept))
                kept = []
            kept.append((at + dice.randrange(-jitter, jitter + 1), stream(n)))
        gaps = [] if silent else [Gap("link_lost", 100 * hole, 100 * end)]
        return output(ours), Recording(runs=[*runs, output(kept)], gaps=gaps, last=50_000), sum(
            len(data) for _, data in ours[hole:end])

    def test_a_declared_hole_in_output_that_repeats_is_no_defect(self):
        dice = random.Random(5)
        for kind in self.STREAMS:
            for jitter in (0, 80):
                for _ in range(8):
                    ours, recording, lost = self.recorded(kind, dice, jitter)
                    tally = compared(ours, recording).tally
                    self.assertEqual([tally[name] for name in ("missing", "different", "extra", "unexplained")], [0] * 4, kind)
                    self.assertAlmostEqual(tally["declared"], lost, delta=700)

    def test_a_silent_hole_in_the_same_output_is_found(self):
        dice = random.Random(6)
        for kind in self.STREAMS:
            ours, recording, lost = self.recorded(kind, dice, silent=True)
            self.assertGreaterEqual(compared(ours, recording).tally["missing"], lost, kind)

    def test_time_is_compared_only_where_output_was(self):
        ours = output((60_000 * n, b"minute %d\r\n" % n) for n in range(61))
        whole = compared(ours, Recording(runs=[ours], last=3_600_000))
        self.assertEqual(whole.compared_ms, 3_600_000)
        said = compared(ours, Recording(runs=[ours], gaps=[Gap("unexplained", 0, 3_600_000)], last=3_600_000))
        self.assertEqual((said.compared_ms, said.declared_ms, said.tally["unexplained"]), (0, 3_600_000, 1))


class SevenDayTests(unittest.TestCase):
    ROW = {"bytes": {"equal": 20_000_000, "compared_ms": 700 * 3_600_000}, "screens": {}, "short": {"programs": 9},
           "roster": {"seen": 9}, "captures": ["a"], "terminals": list("abcde"), "unread": 0, "lag99": 1, "lagmax": 1,
           "probe": {"leaks": {}}, "failures": [[kind, 1, False, 3] for kind in recorded.TRIED]}

    def gaps(self, **other):
        table = Table()
        recorded.recording(table, [{**self.ROW, **other}], 169)
        return table.rows[0]["verdict"], table.rows[0]["reason"]

    def test_a_pass_needs_enough_of_everything(self):
        self.assertEqual(self.gaps(), ("pass", ""))
        minute = {"equal": 20_000_000, "compared_ms": 60_000}
        for other, reason in (
                ({"bytes": minute}, "terminal_hours"), ({"bytes": {}}, "no_captures"), ({"terminals": ["a"]}, "compared_terminals"),
                ({"bytes": {**self.ROW["bytes"], "equal": 12}}, "compared_terminals"), ({"unread": 1}, "unread"),
                ({"roster": {}}, "none"), ({"short": {}}, "none")):
            self.assertEqual(self.gaps(**other), ("not enough data", reason))

    def test_what_was_lost_for_a_reason_is_in_the_table(self):
        table = Table()
        recorded.recording(table, [{**self.ROW, "bytes": {**self.ROW["bytes"], "equal": 9_000_000, "explained": 1_000_000},
                                    "short": {"programs": 9, "declared": 4}}], 169)
        rows = {row["id"]: (row["value"], row["sample"], row["verdict"]) for row in table.rows}
        self.assertEqual(rows["explained"], (10, 10_000_000, "no goal"))
        self.assertEqual(rows["short_declared"], (4, 9, "no goal"))

    def test_nothing_passes_on_a_handful(self):
        few = {"bytes": {"equal": 9_000_000, "compared_ms": 3_600_000}, "screens": {"equal": 10, "characters": 900}, "short": {
            "programs": 5}, "roster": {"seen": 6}, "probe": {"planted": 7, "leaks": {}}, "lag99": 3, "lagmax": 9, "captures": ["a"],
            "terminals": ["a"], "unread": 0, "failures": []}
        table = Table()
        recorded.recording(table, [few], 1)
        self.assertNotIn("pass", {row["verdict"] for row in table.rows})
        self.assertEqual({row["reason"] for row in table.rows if row["verdict"] == "not enough data"}, {"more", "hours"})

    def test_hours_without_a_recorder_do_not_count(self):
        def hours(runs):
            return watched_hours([{"at": n * 60_000, "running": running} for n, running in enumerate(runs)])

        self.assertEqual(hours([False] * 100), 0)
        self.assertAlmostEqual(hours([True] * 61 + [False] * 60 + [True]), 1)

    def evidence(self, spans, **failure):
        found = failures.Evidence()
        for key, first, last in spans:
            found.found(key, "c0", first, last)
        return found.terminals({"kind": "core_restart", "at": 1_000_000, "until": 1_005_000, "core": "c0", **failure}, [])

    def test_a_failure_counts_only_with_output_around_it(self):
        around = [(key, first, last) for key in "abc" for first, last in ((900_000, 999_000), (1_006_000, 1_100_000))]
        self.assertEqual(self.evidence(around), 3)
        self.assertEqual(self.evidence([(key, 0, 500_000) for key in "abcdef"]), 0)
        self.assertEqual(self.evidence([(key, 900_000, 999_000) for key in "abcdef"]), 0)  # nobody came back
        self.assertEqual(self.evidence([*around[:2], *around[2:6:2]]), 1)
        self.assertEqual(self.evidence(around, core="another"), 0)
        # After a reboot new programs show that recording went on.
        reborn = [(key, 900_000, 999_000) for key in "abc"] + [(key, 1_006_000, 1_100_000) for key in "xyz"]
        self.assertEqual((self.evidence(reborn), self.evidence(reborn, kind="reboot")), (0, 3))
        self.assertEqual(self.gaps(failures=[[kind, 1, False, 2] for kind in recorded.TRIED]), ("not enough data", "failures"))

    def test_a_note_needs_an_interruption_in_the_recording(self):
        found = failures.Evidence()
        for key in "abc":
            found.found(key, "c0", 0, 5_000_000)
        note = {"kind": "reconnect", "at": 2_000_000, "until": 2_000_000, "noted": True}
        self.assertEqual(found.terminals(note, []), 0)
        found.interruption([1_800_000])
        self.assertEqual(found.terminals(note, []), 3)
        restart = {"kind": "core_restart", "at": 1_795_000, "until": 1_801_000}
        self.assertEqual(found.terminals(note, [restart]), 0)  # that is what interrupted it

    def test_only_a_gap_within_a_failure_is_explained(self):
        known = failures.Known.__new__(failures.Known)
        known.rows = [{"kind": "core_restart", "at": 1_000_000, "until": 1_005_000}]
        self.assertTrue(known.explain(Gap("core_restarted", 999_000, 1_006_000)))
        self.assertFalse(known.explain(Gap("unexplained", 0, 3_600_000)))
        self.assertFalse(known.explain(Gap("unexplained", 2_000_000, 2_000_001)))
        known.rows[0]["noted"] = True
        self.assertFalse(known.explain(Gap("core_restarted", 999_000, 1_006_000)))


class ShareTests(unittest.TestCase):
    def test_the_sample_for_a_claim_that_is_looked_at_every_day(self):
        self.assertEqual([stats.needed_always(0.999, misses) for misses in (0, 1)], [4875, 7923])
        self.assertEqual(stats.needed_always(0.95), 96)
        for misses, n in ((0, 100), (3, 1000), (50, 100)):
            low, high = stats.always(misses, n, 0.001)
            exact = stats.share(n - misses, n)
            # Wider than the interval for a single look, and around the share.
            self.assertTrue(low <= 1 - exact[1] <= misses / n <= 1 - exact[0] <= high)

    def test_looking_every_day_does_not_help(self):
        dice, passed = random.Random(7), 0
        need = [stats.needed_always(0.999, misses) for misses in range(80)]
        for _ in range(400):
            n = misses = 0
            for _ in range(60):
                n += 600
                misses += sum(dice.random() < 0.05 for _ in range(12))  # 600 at 99.9 % give 0.6
                if misses < 80 and n >= need[misses]:
                    passed += 1
                    break
        self.assertLess(passed, 12)

    def test_phrases_of_one_terminal_are_lost_together(self):
        alone = [(1, 1)] * 5988 + [(0, 1)] * 12
        together = [(12, 12)] * 499 + [(0, 12)]
        self.assertAlmostEqual(stats.design_effect(alone), 1, 2)
        self.assertGreater(stats.design_effect(together), 11)
        self.assertLess(stats.clustered(together, 0.999)[0], stats.clustered(alone, 0.999)[0])

    def test_one_terminal_in_a_hundred_that_loses_everything_does_not_pass(self):
        dice, passed = random.Random(8), 0
        for _ in range(200):
            clusters = [(0 if dice.random() < 0.01 else phrases.EACH_TERMINAL, phrases.EACH_TERMINAL) for _ in range(450)]
            passed += stats.clustered(clusters, 0.999)[0] >= 0.999
        self.assertLess(passed, 10)

    def phrases(self, outcomes, clusters, reviews=()):
        table = Table()
        score.phrases(table, [{"clusters": clusters, "hits": 9, "table": [
            [language, kind, outcome, count] for language in ("japanese", "other")
            for kind in ("plain", "wrapped", "broken", "redrawn", "long") for outcome, count in outcomes.items()]}], reviews)
        return table.rows[0]

    def test_a_pass_needs_many_terminals_and_days(self):
        many = [[f"k{n}", f"d{n % 7}", 12, 0] for n in range(500)]
        self.assertEqual(self.phrases({"found": 600}, many)["verdict"], "pass")
        for clusters in ([["k", "d", 6000, 0]], [[f"k{n}", "d", 12, 0] for n in range(500)]):
            row = self.phrases({"found": 600}, clusters)
            self.assertEqual((row["verdict"], row["reason"]), ("not enough data", "clusters_few"))

    def test_a_mask_without_a_secret_counts_against_the_goal(self):
        clusters = [[f"k{n}", f"d{n % 7}", 12, n % 10 == 0] for n in range(500)]
        row = self.phrases({"found": 600, "overmasked": 5}, clusters)
        self.assertEqual((row["verdict"], round(row["value"], 1)), ("fail", 99.2))
        # The owner may say that they were secrets after all.
        reviews = [{"secret": True, "phrase": [f"k{n}", f"d{n % 7}", 0, "plain", "other", "", "overmasked"]} for n in range(0, 500, 10)]
        self.assertEqual(self.phrases({"found": 600, "overmasked": 5}, clusters, reviews)["value"], 100)


class SecretTests(unittest.TestCase):
    VALUE = "sk-ant-api03-" + "Qx7" * 16

    def examined(self, text, uid="u"):
        class Search:
            def search(self, words, _):
                return [Hit(uid, 1, 1, text)] if words.casefold() in text.casefold() else []

        examination = compare.Examination.__new__(compare.Examination)
        examination.recorder = Search()
        return examination.findable(self.VALUE, None)

    def test_the_faithful_recorder_masks_no_more_than_the_secret(self):
        # In a drawing the next row follows a cursor move and no blank. What
        # was taken for a part of the secret was then masked everywhere.
        drawn = b"\x1b[5;1HDB_PASSWORD=Qx7Qx7Qx7Qx7\x1b[6;1Hseal-probe 000000007 1798184971610"
        self.assertEqual(mask(drawn), drawn.replace(b"Qx7Qx7Qx7Qx7", b"*" * 12))

    def test_the_public_beginning_of_a_secret_is_none(self):
        manual = 'if value.startswith("sk-ant-api03-"): # rule'
        self.assertFalse(self.examined(manual))
        self.assertFalse(compare.leaked(self.VALUE, [manual.encode()]))
        self.assertTrue(self.examined("using " + self.VALUE))
        self.assertTrue(compare.leaked(self.VALUE, [b"a cut one: " + self.VALUE[20:29].encode()]))


if __name__ == "__main__":
    unittest.main()
