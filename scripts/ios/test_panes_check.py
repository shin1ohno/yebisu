"""The N-pane observer accepts only two distinct receiving terminals for panes 3 and 4."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("panes_check", Path(__file__).with_name("panes-check.py"))
panes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(panes)


def typed(terminal, text):
    return {"terminal": terminal, "bytes": list(text.encode())}


class PanesEvidenceTests(unittest.TestCase):
    def test_two_distinct_terminals_pass(self):
        wire = [typed("t1", "P9-native"), typed("t5", "PN-pane4\r"), typed("t4", "PN-pane3\r"),
                {"method": "doc.get"}]
        self.assertEqual(panes.validate(wire), {b"PN-pane3": "t4", b"PN-pane4": "t5"})

    def test_one_terminal_for_both_fails(self):
        with self.assertRaisesRegex(ValueError, "one terminal"):
            panes.validate([typed("t4", "PN-pane3"), typed("t4", "PN-pane4")])

    def test_missing_or_duplicated_sentinel_fails(self):
        with self.assertRaisesRegex(ValueError, "PN-pane4 reached 0"):
            panes.validate([typed("t4", "PN-pane3")])
        with self.assertRaisesRegex(ValueError, "PN-pane3 reached 2"):
            panes.validate([typed("t4", "PN-pane3"), typed("t6", "PN-pane3"), typed("t5", "PN-pane4")])

    def test_malformed_receipts_fail(self):
        with self.assertRaisesRegex(ValueError, "invalid input bytes"):
            panes.validate([{"terminal": "t4", "bytes": [300]}])
        with self.assertRaisesRegex(ValueError, "without a terminal"):
            panes.validate([{"bytes": list(b"PN-pane3")}])

    def test_the_xctest_command_runs_only_the_panes_test(self):
        command = panes.xcodebuild_test_command(Path("/p"), "DEV", Path("/d"), Path("/r"))
        self.assertIn("-only-testing:SmokeOracle/SmokeQA/testPanesCore()", command)
        self.assertEqual(sum(arg.startswith("-only-testing") for arg in command), 1)
        self.assertIn("id=DEV", command)


if __name__ == "__main__":
    unittest.main()
