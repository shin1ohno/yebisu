"""The host half of scripts/bell/phone_e2e.py against the real yebisu-bell.

    python3 -I -B scripts/bell/phone_lab_check.py target/debug/yebisu-bell

Once with a pretended app that behaves, and with some that do not, which the
oracle has to notice. Not in scripts/tests, because `just test` has no built
program there and a skipped test proves nothing; phone.yml runs it (job bell).
"""
import contextlib
import io
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import phone_e2e  # noqa: E402
from phone_lab import cases, pretend  # noqa: E402

PROGRAM = Path()


class Swapped(pretend.PretendedApp):
    """Allows when the owner refuses."""

    def _send(self, tap, words):
        super()._send({"許可": "拒否", "拒否": "許可"}.get(tap, tap), words)


class Eager(pretend.PretendedApp):
    """Its button belongs to whatever question is the current one."""

    def do_strike(self, tap):
        self.card = self._cards()[-1]
        return super().do_strike(tap)


class Boastful(pretend.PretendedApp):
    """Always says that the answer was taken."""

    def do_status(self):
        return {**super().do_status(), "status": cases.TAKEN}


class Twice(pretend.PretendedApp):
    """Presses once more, with a new number, because no reply came at once."""

    def _send(self, tap, words):
        super()._send(tap, words)
        super()._send(tap, words)


class RealProgramTests(unittest.TestCase):
    def conduct(self, kind, names):
        app = phone_e2e.Pretended()
        with tempfile.TemporaryDirectory() as work, contextlib.redirect_stdout(io.StringIO()):
            original, phone_e2e.PretendedApp = phone_e2e.PretendedApp, kind
            try:
                results = phone_e2e.conduct(PROGRAM, Path(work), app, names, 60)
            finally:
                phone_e2e.PretendedApp = original
            self.assertTrue(list(Path(work).glob("record/*.jsonl")))
        return {result["case"]: result["problems"] for result in results}

    def test_an_app_that_behaves(self):
        found = self.conduct(pretend.PretendedApp, [*cases.CASES, "notices"])
        self.assertEqual(found, {name: [] for name in ["pairing", *cases.CASES, "notices", "record", "app"]})

    def test_apps_that_do_not(self):
        self.assertIn("WRONG", self.conduct(Swapped, ["deny"])["deny"][0])
        self.assertTrue(any("WRONG" in text for text in self.conduct(Eager, ["replaced"])["replaced"]))
        self.assertTrue(self.conduct(Boastful, ["terminal-first"])["terminal-first"])
        self.assertTrue(self.conduct(Twice, ["allow"])["allow"])


if __name__ == "__main__":
    if len(sys.argv) < 2 or not Path(sys.argv[1]).is_file():
        sys.exit("usage: phone_lab_check.py /path/to/yebisu-bell")
    PROGRAM = Path(sys.argv.pop(1)).resolve()
    unittest.main()
