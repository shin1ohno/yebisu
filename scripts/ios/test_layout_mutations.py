"""Every layout source mutation still has its anchor (#244).

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_layout_mutations.py'

layout-mutations.py replaces one exact source fragment per case. When a
feature PR rewrites that fragment, the case can no longer run; the CI step
reached it only after the 31 cases before it (43 min, #244), and #234's own
run hit the job timeout first. This runs on every `just test`, in a second,
so the PR that rewrites a mutated line fails here. Pure file reads; no build.
"""

import importlib.util
import json
from pathlib import Path
import re
import tempfile
import unittest

HERE = Path(__file__).resolve().parent


def load():
    spec = importlib.util.spec_from_file_location("layout_mutations", HERE / "layout-mutations.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class LayoutMutationAnchors(unittest.TestCase):
    def setUp(self):
        self.module = load()

    def test_every_anchor_occurs_exactly_once(self):
        self.assertEqual(self.module.stale_anchors(), [])

    def test_every_mutation_changes_its_source(self):
        for name, _, old, new, _ in self.module.CASES:
            with self.subTest(name):
                self.assertNotEqual(old, new)

    def test_case_names_are_unique(self):
        names = [case[0] for case in self.module.CASES]
        self.assertEqual(len(names), len(set(names)))

    def test_a_rewritten_anchor_is_reported(self):
        # Negative control: the check must name a case whose fragment is gone
        # (the #244 shape) and one whose fragment now occurs twice.
        name, filename, old, new, test = self.module.CASES[0]
        source = (self.module.SRC / filename).read_text()
        twice = next(line for line in source.splitlines() if source.count(line) > 1 and line.strip())
        self.module.CASES = [("gone", filename, old + "\n// not in the source", new, test),
                             ("twice", filename, twice, new, test), (name, filename, old, new, test)]
        self.assertEqual(self.module.stale_anchors(),
                         [f"gone: source anchor must occur exactly once in {filename}",
                          f"twice: source anchor must occur exactly once in {filename}"])

    def test_main_refuses_before_any_build(self):
        # main() must stop on a stale anchor before it runs the first baseline.
        self.module.CASES = [("gone", "layout.rs", "// not in the source", "", "layout::tests::x")]
        self.module.run = lambda *_: self.fail("a baseline ran despite a stale anchor")
        with self.assertRaises(SystemExit) as raised:
            self.module.main()
        self.assertIn("gone: source anchor must occur exactly once in layout.rs", str(raised.exception))


class LayoutMutationSelection(unittest.TestCase):
    """--select and --check-anchors (owner decision 2026-12-04): pure file reads, no build."""

    def setUp(self):
        self.module = load()
        self.module.run = lambda *_: self.fail("a selection mode ran a test")

    def main(self, *argv):
        import contextlib
        import io
        stdout = io.StringIO()
        with contextlib.redirect_stdout(stdout):
            self.module.main(argv)
        return stdout.getvalue()

    def test_a_source_file_and_its_test_files_select_its_cases(self):
        footer = [name for name, filename, *_ in self.module.CASES if filename == "shell/footer.rs"]
        self.assertEqual(len(footer), 3)
        for path in ("crates/yebisu/src/shell/footer.rs", "crates/yebisu/src/shell/footer_tests.rs",
                     "crates/yebisu/src/shell/footer_tests/hosts.rs"):
            with self.subTest(path=path):
                self.assertEqual(self.module.select([path]), footer)

    def test_unrelated_paths_select_nothing_and_the_script_selects_everything(self):
        self.assertEqual(self.module.select(["crates/yebisu/src/shell/footers.rs", "Cargo.lock",
                                             ".github/workflows/ci.yml", "scripts/ios/p12-mutations.py",
                                             "crates/yebisu/src/layout/tests/minimums.rs", "crates/yebisu/src/main.rs",
                                             "scripts/ios/test_p12_oracle.py"]), [])
        for path in ("scripts/ios/layout-mutations.py", "scripts/ios/named_test_files.py"):
            with self.subTest(path=path):
                self.assertIsNone(self.module.select([path]))
        self.assertEqual(self.module.FULL_SET_FILES, ("scripts/ios/layout-mutations.py", "scripts/ios/named_test_files.py"))

    def test_every_case_is_selected_by_each_file_that_defines_its_named_test(self):
        # Review B1 of PR #319: a change to the test that kills a mutant runs that mutant. A diff of only
        # the case's test-defining files, or of any one of them, selects the case.
        for name, _, _, _, test in self.module.CASES:
            files = self.module.defining_files(self.module.ROOT, test)
            with self.subTest(name=name, files=files):
                self.assertIn(name, self.module.select(files))
                for path in files:
                    self.assertIn(name, self.module.select([path]))

    def test_each_test_resolves_to_the_file_that_defines_its_function(self):
        # Independent of the module walk: the last file defines `fn <test>`, and its directory is one
        # that test_panics() accepts for the intended failure.
        for name, _, _, _, test in self.module.CASES:
            files = self.module.defining_files(self.module.ROOT, test)
            with self.subTest(name=name, files=files):
                self.assertRegex((self.module.ROOT / files[-1]).read_text(), rf"\bfn {re.escape(test.split('::')[-1])}\b")
                self.assertTrue(any(f"panicked at {files[-1]}".startswith(prefix)
                                    for prefix in self.module.test_panics(test)), files[-1])

    def test_a_test_file_away_from_the_source_selects_the_cases_it_defines(self):
        # The B1 reproductions: before this rule each of these selected no case.
        for path, expected in (
            ("crates/yebisu/src/layout/tests/minimum.rs", ["minimum-206"]),
            ("crates/yebisu/src/settings_pages/tests/persistence.rs", ["l1-input-options-saved"]),
            ("crates/yebisu/src/shell/sidebar_tests/order.rs", ["l3-agents-order"]),
            ("crates/yebisu/src/shell/hosts_sheet_tests/scan.rs", ["l7-double-scan"]),
            ("crates/yebisu/src/shell/fit_tests/too_small.rs", ["l9-no-send-too-small"]),
            ("crates/yebisu/src/palette/tests/model.rs", ["l6-catalog-filter"]),
            ("crates/yebisu/src/shell/herdr2_frame_tests/session.rs", ["l8-status-less", "l8-error-order"]),
            ("crates/yebisu/src/layout/tests.rs", ["minimum-206", "pane-mode-568", "m4-then-m3"]),
        ):
            with self.subTest(path=path):
                self.assertEqual(self.module.select([path]), expected)

    def test_a_shared_test_helper_selects_the_cases_whose_tests_use_it(self):
        # Review M1 of PR #319: before this rule the first three selected no case.
        for path, expected in (
            ("crates/yebisu/src/palette/tests/support.rs", ["l6-catalog-filter"]),
            ("crates/yebisu/src/settings_pages/tests/support.rs",
             ["l1-input-options-saved", "l1-saved-after-write", "l1-toolbar-sheet-sync"]),
            ("crates/yebisu/src/hosts/test_support.rs",
             ["l2a-reconnect-condition", "l3-notification-target", "l8-status-less", "l8-error-order", "l8-new-space"]),
            ("crates/yebisu/src/core/screen_tests/support.rs", ["l2c-herdr2-active-only", "l2c-per-pane-minimum"]),
            ("crates/yebisu/src/host_settings/test_support.rs", []),
            ("crates/yebisu/src/terminal_links.rs", []),
        ):
            with self.subTest(path=path):
                self.assertEqual(self.module.select([path]), expected)
        # A mock built only for tests and the Simulator is a helper too (answer 1 of task 9b300954581f4554).
        self.assertEqual(len(self.module.select(["crates/yebisu/src/mock_peer.rs"])), 16)

    def test_select_prints_names_or_all(self):
        with tempfile.TemporaryDirectory() as tmp:
            changed = Path(tmp) / "changed.txt"
            changed.write_text("crates/yebisu/src/shell/tab_row_tests.rs\n")
            self.assertEqual(self.main("--select", str(changed)), "l2a-close-hit\n")
            changed.write_text("scripts/ios/layout-mutations.py\n")
            self.assertEqual(self.main("--select", str(changed)), "all\n")

    def test_check_anchors_passes_today_and_fails_on_a_stale_anchor(self):
        self.assertIn("all 35 source anchors occur exactly once", self.main("--check-anchors"))
        self.module.CASES = [("gone", "layout.rs", "// not in the source", "", "layout::tests::x")]
        with self.assertRaises(SystemExit) as raised:
            self.main("--check-anchors")
        self.assertEqual(str(raised.exception), "gone: source anchor must occur exactly once in layout.rs")


class LayoutMutationOrder(unittest.TestCase):
    """main() runs every baseline on the unmodified source first (issue #257),
    then each mutation, and keeps both gates. `run` is faked; no build."""

    def setUp(self):
        self.module = load()
        self.temporary = tempfile.TemporaryDirectory()
        root = Path(self.temporary.name)
        self.module.SRC = root / "src"
        self.module.OUT = root / "out"
        self.module.SRC.mkdir()
        self.originals = {"a.rs": "fn a() { 1 }\n", "b.rs": "fn b() { 2 }\n"}
        for filename, text in self.originals.items():
            (self.module.SRC / filename).write_text(text)
        self.module.CASES = [("first", "a.rs", "{ 1 }", "{ 0 }", "a::tests::one"),
                             ("second", "b.rs", "{ 2 }", "{ 0 }", "b::tests::two")]
        self.calls = []
        self.fail_baseline = None
        self.survivor = None

    def tearDown(self):
        self.temporary.cleanup()

    def sources(self):
        return {name: (self.module.SRC / name).read_text() for name in self.originals}

    def fake_run(self, name, test):
        self.calls.append((name, self.sources()))
        if name.endswith("-baseline"):
            if name == self.fail_baseline:
                return 101, f"test {test} ... FAILED\n0 passed; 1 failed", 0.1
            return 0, f"test {test} ... ok\n1 passed; 0 failed", 0.1
        if name == self.survivor:
            return 0, f"test {test} ... ok\n1 passed; 0 failed", 0.2
        module = test.split("::tests::")[0]
        return 101, f"test {test} ... FAILED\npanicked at crates/yebisu/src/{module}/tests/x.rs:1:1", 0.2

    def test_every_baseline_runs_on_the_unmodified_source_before_any_mutation(self):
        self.module.run = self.fake_run
        self.module.main()
        self.assertEqual([name for name, _ in self.calls],
                         ["first-baseline", "second-baseline", "first", "second"])
        for name, sources in self.calls[:2]:
            with self.subTest(name):
                self.assertEqual(sources, self.originals)
        self.assertEqual(self.calls[2][1], {"a.rs": "fn a() { 0 }\n", "b.rs": "fn b() { 2 }\n"})
        self.assertEqual(self.calls[3][1], {"a.rs": "fn a() { 1 }\n", "b.rs": "fn b() { 0 }\n"})
        self.assertEqual(self.sources(), self.originals)
        verdict = json.loads((self.module.OUT / "verdict.json").read_text())
        self.assertEqual([(case["mutation"], case["baseline_seconds"], case["mutation_seconds"])
                          for case in verdict["cases"]], [("first", 0.1, 0.2), ("second", 0.1, 0.2)])

    def test_named_cases_run_alone_and_unknown_names_refuse(self):
        self.module.run = self.fake_run
        self.module.main(["second"])
        self.assertEqual([name for name, _ in self.calls], ["second-baseline", "second"])
        verdict = json.loads((self.module.OUT / "verdict.json").read_text())
        self.assertEqual([case["mutation"] for case in verdict["cases"]], ["second"])
        with self.assertRaises(SystemExit) as raised:
            self.module.main(["third"])
        self.assertEqual(str(raised.exception), "unknown mutation(s): ['third']")

    def test_a_failing_baseline_stops_before_any_mutation(self):
        # Negative control for the baseline gate: the second test fails on the
        # original source, so no source is mutated and no mutation runs.
        self.module.run = self.fake_run
        self.fail_baseline = "second-baseline"
        with self.assertRaises(SystemExit) as raised:
            self.module.main()
        self.assertEqual(str(raised.exception), "second: baseline did not run and pass the named regression")
        self.assertEqual([name for name, _ in self.calls], ["first-baseline", "second-baseline"])
        self.assertEqual(self.sources(), self.originals)

    def test_a_surviving_mutation_still_fails_and_restores_the_source(self):
        # Negative control for the mutation gate.
        self.module.run = self.fake_run
        self.survivor = "second"
        with self.assertRaises(SystemExit) as raised:
            self.module.main()
        self.assertEqual(str(raised.exception), "second: intended assertion failure not observed")
        self.assertEqual(self.sources(), self.originals)


if __name__ == "__main__":
    unittest.main()
