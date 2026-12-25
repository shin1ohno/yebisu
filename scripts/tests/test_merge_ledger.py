"""scripts/parity/merge-ledger.py: two branches that change different fields of one record merge."""
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "parity" / "merge-ledger.py"


class MergeLedger(unittest.TestCase):
    def merge(self, base, ours, theirs):
        with tempfile.TemporaryDirectory() as folder:
            paths = [Path(folder) / name for name in ("base", "ours", "theirs")]
            for path, records in zip(paths, (base, ours, theirs)):
                path.write_text(records if isinstance(records, str) else json.dumps(records), encoding="utf-8")
            code = subprocess.run([sys.executable, "-I", str(SCRIPT), *map(str, paths)], check=False).returncode
            text = paths[1].read_text(encoding="utf-8")
        return code, text

    def test_fields_of_both_sides_are_kept(self):
        base = [{"issue": 1, "reason": "a"}, {"issue": 2, "reason": "b"}]
        ours = [{"issue": 1, "reason": "a", "state": "tested", "tests": ["x"]}, {"issue": 2, "reason": "b"}]
        theirs = [{"issue": 1, "reason": "new", "state": "fixed", "tests": ["y", "x"]}, {"issue": 2, "reason": "b"}, {"issue": 3}]
        code, text = self.merge(base, ours, theirs)
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(text), [{"issue": 1, "reason": "new", "state": "fixed", "tests": ["x", "y"]},
                                            {"issue": 2, "reason": "b"}, {"issue": 3}])
        self.assertEqual(len(text.splitlines()), 5, "one record on a line")

    def test_a_function_keeps_the_better_state(self):
        base = [{"id": "F1", "now": "no"}]
        for ours, theirs in (("yes", "partial"), ("partial", "yes")):
            with self.subTest(ours=ours):
                _, text = self.merge(base, [{"id": "F1", "now": ours}], [{"id": "F1", "now": theirs}])
                self.assertEqual(json.loads(text)[0]["now"], "yes")

    def test_a_file_that_is_no_ledger_is_left_to_git(self):
        code, text = self.merge([], "<<<<<<< not JSON", [])
        self.assertEqual((code, text), (1, "<<<<<<< not JSON"))


if __name__ == "__main__":
    unittest.main()
