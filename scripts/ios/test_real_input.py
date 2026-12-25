"""Runs the tests beside the real-input suite's own code, which the discovery of `just test` does not enter."""
from pathlib import Path
import subprocess
import sys
import unittest

FOLDER = Path(__file__).resolve().parent / "real-input"


class RealInputTest(unittest.TestCase):
    def test_its_own_tests_pass(self):
        done = subprocess.run([sys.executable, "-I", "-B", "-m", "unittest", "discover", "-s", str(FOLDER), "-p",
                               "test_*.py"], capture_output=True, text=True, check=False)
        self.assertEqual(done.returncode, 0, done.stderr[-4000:])


if __name__ == "__main__":
    unittest.main()
