"""Every defect of a recorder makes the score that names it fail, and a
recorder without defects passes every goal. All nights here are generated."""

import collections
import contextlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SEAL = Path(__file__).resolve().parents[1] / "recall-seal"
sys.path.insert(0, str(SEAL))

from fake.recorder import Fake  # noqa: E402
from fake.world import ENGLISH, JAPANESE, InProcess, World  # noqa: E402
from yebisu_seal import compare, phrases, recorded, score  # noqa: E402
from yebisu_seal.cli import parser  # noqa: E402
from yebisu_seal.load import change  # noqa: E402
from yebisu_seal.say import Refusal  # noqa: E402
from yebisu_seal.table import Table  # noqa: E402


def quiet(step, *arguments):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        step(*arguments)
    return out.getvalue()


class ScoreTests(unittest.TestCase):
    def world(self, defects=(), **size):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        (root / "state").mkdir()
        self.state = root / "state"
        world = World(root / "home", str(self.state), **size)
        return world, InProcess(Fake(self.state, defects))

    def options(self, *more):
        return parser().parse_args(["--core-state", "/none", "score", "--jobs", "1", *more])

    def judged(self, world, recorder, *options):
        options = self.options(*options)
        self.out = quiet(phrases.run, world.home, recorder, options) + quiet(compare.run, world.home, recorder, options)
        result = score.score(world.home)
        self.misses = {reason for reason, count in result["misses"].items() if count}
        return {row["id"]: row for row in result["rows"]}

    def failed(self, table):
        return {name for name, row in table.items() if row["would_be"] == "fail"}

    def fail_with(self, *defects):
        return self.failed(self.judged(*self.world(defects, terminals=12, scenes=16)))

    def test_no_defect_no_failure(self):
        self.assertEqual(self.fail_with(), set())
        self.assertEqual(self.misses, set())

    def test_a_line_lost_in_silence(self):
        self.assertEqual(self.fail_with("lose"), {"gaps", "probe", "bytes", "phrases", "screens"})
        self.assertIn("not recorded", self.misses)

    def test_a_declared_loss_is_a_miss_but_not_a_silent_gap(self):
        # What nobody recorded cannot be found, and nothing had failed that
        # would excuse losing so much.
        failed = self.fail_with("declare")
        self.assertLessEqual({"phrases", "declared", "declared_bytes"}, failed)
        self.assertFalse(failed & {"gaps", "bytes", "screens", "probe", "short"})
        self.assertIn("declared gap", self.misses)

    def test_a_hit_that_opens_the_wrong_moment(self):
        self.assertEqual(self.fail_with("wrong_moment"), {"phrases"})
        self.assertEqual(self.misses, {"wrong moment"})

    def test_text_that_never_reached_the_index(self):
        self.assertEqual(self.fail_with("unindexed"), {"phrases"})
        self.assertTrue(self.misses & {"extraction", "wrong moment"})

    def test_a_search_that_misses_what_it_has(self):
        self.assertEqual(self.fail_with("deaf"), {"phrases"})
        self.assertEqual(self.misses, {"search"})

    def test_a_secret_that_was_stored(self):
        self.assertEqual(self.fail_with("leak"), {"secrets"})

    def test_a_damaged_recording(self):
        self.assertLessEqual({"gaps", "probe", "bytes", "short"}, self.fail_with("damaged"))

    def test_a_perfect_recorder_passes_every_goal_with_a_full_sample(self):
        world, recorder = self.world(terminals=5, scenes=24)
        world.everything_else()
        table = self.judged(world, recorder)
        self.assertGreaterEqual(table["phrases"]["sample"], 4875, self.out)
        self.assertEqual({name: row["would_be"] for name, row in table.items() if row["would_be"] not in ("pass", "no goal")}, {})
        # Marked as generated, so all of this proves nothing.
        self.assertEqual({row["verdict"] for row in table.values()}, {"generated"})
        self.assertEqual(score.score(world.home)["result"], "not_judged")

    def arm(self, seconds, **more):
        return {"seconds": seconds, "cpu_ms": 40, "winches": 0, "resized": 0, **more}

    def effect(self, on, off, how="stopped"):
        rows = Table()
        score.effect(rows, [{"kind": "agent", "how": how, "on": self.arm(*on[index % len(on)]) if isinstance(on[0], tuple) else self.arm(
            on[index % len(on)]), "off": self.arm(off)} for index in range(12)], [], [])
        return {row["id"]: row["verdict"] for row in rows.rows}

    def test_a_slower_program_fails_and_noise_decides_nothing(self):
        self.assertEqual(self.effect([5.5, 5.6, 5.4], 5.0)["slower"], "fail")
        self.assertEqual(self.effect([5.0, 5.01, 4.99], 5.0)["slower"], "pass")
        self.assertEqual(self.effect([4.0, 6.0, 5.1], 5.0)["slower"], "not enough data")

    def test_a_paused_recorder_may_still_listen(self):
        self.assertEqual(self.effect([5.0, 5.01, 4.99], 5.0, "paused")["slower"], "not enough data")
        self.assertEqual(self.effect([5.5, 5.6, 5.4], 5.0, "paused")["slower"], "fail")

    def test_measuring_again_until_it_looks_good_needs_more_certainty(self):
        rows = [{"on": self.arm(5.0 + 0.1 * (index % 3)), "off": self.arm(5.0), "look": 1} for index in range(12)]
        once, again = change(rows), change([{**row, "look": 4} for row in rows])
        self.assertTrue(again[1] < once[1] and once[2] < again[2])

    def test_a_changed_size_fails(self):
        rows = Table()
        score.effect(rows, [{"kind": "agent", "on": self.arm(5.0, winches=1), "off": self.arm(5.0)}], [{"resized": 0}], [])
        self.assertEqual({row["id"]: row["verdict"] for row in rows.rows}["sizes"], "fail")

    def test_too_few_phrases_claim_nothing(self):
        table = self.judged(*self.world(terminals=2, scenes=24))
        self.assertEqual((table["phrases"]["value"], table["phrases"]["would_be"]), (100.0, "not enough data"))
        self.assertEqual(table["phrases"]["numbers"]["need"], 4875)

    def test_seven_days_need_every_kind_of_failure_and_every_hour(self):
        row = {"bytes": {"equal": 20_000_000, "compared_ms": 700 * 3_600_000}, "screens": {}, "short": {"programs": 9},
               "roster": {"seen": 9}, "captures": ["a"], "terminals": list("abcde"), "unread": 0, "lag99": 1, "lagmax": 1,
               "probe": {"leaks": {}}, "failures": [[kind, 1, False, 3] for kind in recorded.TRIED]}

        def gaps(hours=recorded.HOURS + 1, **other):
            rows = Table()
            recorded.recording(rows, [{**row, **other}], hours)
            return rows.rows[0]["verdict"], rows.rows[0]["reason"]

        self.assertEqual(gaps(), ("pass", ""))
        self.assertEqual(gaps(hours=recorded.HOURS - 1), ("not enough data", "hours"))
        self.assertEqual(gaps(failures=row["failures"][1:]), ("not enough data", "failures"))

    def test_phrases_and_captures_are_used_once(self):
        world, recorder = self.world(terminals=2, scenes=24)
        self.judged(world, recorder)
        options = self.options()
        with self.assertRaises(Refusal) as refused:
            quiet(phrases.run, world.home, recorder, options)
        self.assertEqual(refused.exception.reason, "no_phrases")
        before = {row["id"]: row for row in score.score(world.home)["rows"]}
        self.assertIn("0 captures, ", quiet(compare.run, world.home, recorder, options))
        # Comparing again adds nothing to any sample.
        self.assertEqual({row["id"]: row for row in score.score(world.home)["rows"]}, before)

    def test_a_fixed_recorder_needs_new_recordings(self):
        world, recorder = self.world(terminals=2, scenes=24)
        self.judged(world, recorder)
        recorder.name = "two"
        world.home.period("two", world.now)
        options = self.options()
        with self.assertRaises(Refusal) as refused:
            quiet(phrases.run, world.home, recorder, options)
        self.assertEqual(refused.exception.reason, "no_phrases")
        result = score.score(world.home)
        self.assertEqual((result["period"], result["earlier"]["have"]), (2, 1))
        self.assertEqual(next(row for row in result["rows"] if row["id"] == "phrases")["sample"], 0)

    def test_nothing_private_is_printed(self):
        world, _ = self.world(("lose",), terminals=2, scenes=8, probe=False)
        command = [sys.executable, "-I", "-B", str(SEAL), "--home", str(world.home.path), "--core-state", "/none", "--recorder",
                   f"{sys.executable} -B {SEAL / 'fake' / 'recorder.py'} --state {self.state} --defects lose"]
        # Nobody can say which build answers while none is running.
        shown = ""
        for step in (["phrases", "--limit", "8"], ["compare", "--screens", "3"], ["score"], ["score", "--json"]):
            environment = {name: value for name, value in os.environ.items() if not name.startswith(("HC_", "HERDR_"))}
            done = subprocess.run(command + step, env=environment, capture_output=True, text=True, check=False)
            self.assertIn(done.returncode, (0, 3), done.stderr)
            shown += done.stdout + done.stderr
        self.assertRegex(shown, r"\d+ phrases: ")
        words = collections.Counter(shown.replace("\n", " ").split())
        self.assertFalse([word for word in JAPANESE if len(word) > 1 and word in shown])
        # English words are common, so names and paths are checked instead.
        for actor in world.every():
            self.assertNotIn(actor.uid, shown)
            self.assertNotIn(actor.address, words)
        self.assertNotIn(str(world.home.path), shown)
        self.assertGreater(len(ENGLISH), 0)


if __name__ == "__main__":
    unittest.main()
