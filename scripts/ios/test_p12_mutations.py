"""p12-mutations.py without a build: case selection for pull requests and the anchor check.

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_p12_mutations.py'

Pure file reads and fakes; no cargo and no source file of the repository is written.
"""

import contextlib
import importlib.util
import io
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def load():
    spec = importlib.util.spec_from_file_location("p12_mutations", HERE / "p12-mutations.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main(module, *args):
    """Run main() with argv, returning its stdout; a SystemExit propagates."""
    stdout = io.StringIO()
    with patch.object(sys, "argv", ["p12-mutations.py", *args]), contextlib.redirect_stdout(stdout):
        module.main()
    return stdout.getvalue()


class Selection(unittest.TestCase):
    def setUp(self):
        self.module = load()
        self.names = [case[0] for case in self.module.CASES]

    def test_case_names_are_unique(self):
        self.assertEqual(len(self.names), len(set(self.names)))

    def test_a_source_file_selects_its_own_cases_in_order(self):
        selected = self.module.select(["crates/yebisu/src/app.rs"])
        self.assertEqual(selected, [name for name, filename, *_ in self.module.CASES if filename == "app.rs"])
        self.assertEqual(len(selected), 12)

    def test_an_extra_edit_file_selects_the_case(self):
        self.assertIn("M-F12-settings-close", self.module.select(["crates/yebisu/src/settings_sheet.rs"]))
        self.assertIn("M-F5-close-press", self.module.select(["crates/yebisu/src/terminal_controls.rs"]))

    def test_rust_test_files_beside_the_source_select_its_cases(self):
        for path in ("crates/yebisu/src/native_menus_tests.rs", "crates/yebisu/src/native_menus_tests/palette_parity.rs"):
            with self.subTest(path=path):
                self.assertEqual(self.module.select([path]), ["duplicate-dispatch", "menu-focus", "M-E0"])

    def test_unrelated_paths_select_nothing(self):
        self.assertEqual(self.module.select(["docs/p12-keyless-menus.md", "crates/yebisu/src/find/search.rs",
                                             "crates/yebisu/src/apps.rs", "scripts/ios/test_p12_oracle.py", ""]), [])

    def test_the_script_or_the_oracle_selects_every_case(self):
        for path in self.module.FULL_SET_FILES:
            with self.subTest(path=path):
                self.assertIsNone(self.module.select([path]))
        self.assertEqual(self.module.FULL_SET_FILES, ("scripts/ios/p12-mutations.py", "scripts/ios/p12-oracle.py"))

    def test_the_python_case_resolves_to_the_oracle(self):
        self.assertEqual(self.module.case_files("M-P12-geometry-window", "../../../scripts/ios/p12-oracle.py"),
                         ["scripts/ios/p12-oracle.py"])

    def test_select_mode_prints_names_or_all_and_builds_nothing(self):
        self.module.run = lambda *_: self.fail("--select ran a test")
        with tempfile.TemporaryDirectory() as tmp:
            changed = Path(tmp) / "changed.txt"
            changed.write_text("crates/yebisu/src/shell/host_menus.rs\n")
            self.assertEqual(main(self.module, "--select", str(changed)), "menu-scope-host-space\n")
            changed.write_text("README.md\nscripts/ios/p12-oracle.py\n")
            self.assertEqual(main(self.module, "--select", str(changed)), "all\n")
            changed.write_text("README.md\n")
            self.assertEqual(main(self.module, "--select", str(changed)), "\n")


class Anchors(unittest.TestCase):
    """--check-anchors: every case and EXTRA_EDITS anchor occurs exactly once, checked on a copy."""

    def setUp(self):
        self.module = load()
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.src = Path(self.temporary.name) / "crates/yebisu/src"
        for name, filename, *_ in self.module.CASES:
            for path in self.module.case_files(name, filename):
                (Path(self.temporary.name) / path).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / path, Path(self.temporary.name) / path)
        self.module.SRC = self.src
        self.module.run = lambda *_: self.fail("--check-anchors ran a test")

    def test_todays_anchors_pass(self):
        self.assertEqual(self.module.stale_anchors(), [])
        self.assertIn("all 64 source anchors occur exactly once", main(self.module, "--check-anchors"))

    def test_one_changed_character_fails_with_the_case_name(self):
        name, filename, old, _, _ = self.module.CASES[0]
        path = self.src / filename
        path.write_text(path.read_text().replace(old, old[:-1] + "\u00a7"))  # the last character changed
        with self.assertRaises(SystemExit) as raised:
            main(self.module, "--check-anchors")
        self.assertEqual(str(raised.exception), f"{name}: source anchor must occur exactly once in {filename}")

    def test_a_duplicated_extra_anchor_fails(self):
        filename, old, _ = self.module.EXTRA_EDITS["M-F12-settings-close"][0]
        path = self.src / filename
        path.write_text(path.read_text() + old)
        self.assertEqual(self.module.stale_anchors(),
                         [f"M-F12-settings-close: extra source anchor must occur exactly once in {filename}"])


if __name__ == "__main__":
    unittest.main()
