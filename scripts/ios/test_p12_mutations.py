"""p12-mutations.py without a build: case selection, the anchor check and the run order.

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_p12_mutations.py'

Pure file reads and fakes; no cargo and no source file of the repository is written.
"""

import contextlib
import importlib.util
import io
import json
from pathlib import Path
import shutil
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
    with contextlib.redirect_stdout(stdout):
        module.main(list(args))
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


class RunOrder(unittest.TestCase):
    """A1: every baseline first, one build and run per mutation, a byte check of each restore, and one
    final batch on the restored source. `run` is faked; no build."""

    def setUp(self):
        self.module = load()
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        root = Path(self.temporary.name)
        self.module.SRC = root / "src"
        self.module.OUT = root / "out"
        self.module.SRC.mkdir()
        self.originals = {"a.rs": "fn a() { 1 }\n", "b.rs": "fn b() { 2 }\n", "c.rs": "fn c() { 3 }\n"}
        for filename, text in self.originals.items():
            (self.module.SRC / filename).write_text(text)
        self.module.CASES = [("first", "a.rs", "{ 1 }", "{ 0 }", "a::tests::one"),
                             ("second", "b.rs", "{ 2 }", "{ 0 }", "b::tests::two")]
        self.module.EXTRA_EDITS = {"second": [("c.rs", "{ 3 }", "{ 0 }")]}
        self.module.HEAD_CHECKED = set()
        self.module.run = self.fake_run
        self.calls = []
        self.survivor = None
        self.failing_restored = None

    def sources(self):
        return {name: (self.module.SRC / name).read_text() for name in self.originals}

    def fake_run(self, name, test):
        self.calls.append((name, self.sources()))
        if name.endswith("-baseline") or name.endswith("-restored"):
            if name == self.failing_restored:
                return 101, f"test {test} ... FAILED\n0 passed; 1 failed"
            return 0, f"test {test} ... ok\n1 passed; 0 failed"
        if name == self.survivor:
            return 0, f"test {test} ... ok\n1 passed; 0 failed"
        return 101, f"test {test} ... FAILED\nthread 'x' panicked at src/x.rs:1:1:\nassertion failed"

    def test_baselines_then_one_run_per_mutation_then_one_final_batch(self):
        self.module.main([])
        self.assertEqual([name for name, _ in self.calls],
                         ["first-baseline", "second-baseline", "first", "second", "first-restored", "second-restored"])
        for name, sources in self.calls[:2] + self.calls[4:]:
            with self.subTest(name):
                self.assertEqual(sources, self.originals)
        self.assertEqual(self.calls[2][1], {**self.originals, "a.rs": "fn a() { 0 }\n"})
        self.assertEqual(self.calls[3][1], {**self.originals, "b.rs": "fn b() { 0 }\n", "c.rs": "fn c() { 0 }\n"})
        self.assertEqual(self.sources(), self.originals)
        verdict = json.loads((self.module.OUT / "verdict.json").read_text())
        self.assertEqual([(case["mutation"], case["assertion_failed"], case["restored_bytes_equal"],
                           case["restored_pass"], case["restored_log"]) for case in verdict["mutations"]],
                         [("first", True, True, True, "first-restored.log"),
                          ("second", True, True, True, "second-restored.log")])
        self.assertEqual(len((self.module.OUT / "second-sha256.txt").read_text().splitlines()), 2)

    def test_named_cases_run_alone(self):
        self.module.main(["second"])
        self.assertEqual([name for name, _ in self.calls], ["second-baseline", "second", "second-restored"])

    def test_a_surviving_mutation_fails_and_restores_the_source(self):
        self.survivor = "second"
        with self.assertRaises(SystemExit) as raised:
            self.module.main([])
        self.assertEqual(str(raised.exception), "second: intended assertion failure not observed")
        self.assertEqual(self.sources(), self.originals)
        self.assertFalse((self.module.OUT / "verdict.json").exists())

    def test_a_restore_that_differs_by_one_byte_fails(self):
        real = Path.write_bytes

        def corrupt(path, data):
            return real(path, data + b" " if path.name == "c.rs" else data)
        with patch.object(Path, "write_bytes", corrupt), self.assertRaises(SystemExit) as raised:
            self.module.main([])
        self.assertEqual(str(raised.exception), "second: c.rs differs from the original after restoration")
        self.assertNotIn("first-restored", [name for name, _ in self.calls])
        self.assertFalse((self.module.OUT / "verdict.json").exists())

    def test_a_failing_final_batch_fails_the_run(self):
        self.failing_restored = "second-restored"
        with self.assertRaises(SystemExit) as raised:
            self.module.main([])
        self.assertEqual(str(raised.exception), "second: restored source did not pass the named regression")
        self.assertFalse((self.module.OUT / "verdict.json").exists())

    def test_a_failing_baseline_stops_before_any_mutation(self):
        self.failing_restored = None
        self.module.run = lambda name, test: (101, "0 passed; 1 failed") if name == "second-baseline" else self.fake_run(name, test)
        with self.assertRaises(SystemExit) as raised:
            self.module.main([])
        self.assertEqual(str(raised.exception), "second: baseline did not run and pass the named regression")
        self.assertEqual([name for name, _ in self.calls], ["first-baseline"])
        self.assertEqual(self.sources(), self.originals)


if __name__ == "__main__":
    unittest.main()
