"""p12-mutations.py without a build: case selection, the anchor check and the run order.

    python3 -I -B -m unittest discover -s scripts/ios -p 'test_p12_mutations.py'

Pure file reads and fakes; no cargo and no source file of the repository is written.
"""

import contextlib
import importlib.util
import io
import json
from pathlib import Path
import re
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
        self.assertEqual(self.module.select(["crates/yebisu/src/native_menus_tests/palette_parity.rs"]),
                         ["duplicate-dispatch", "menu-focus", "M-E0"])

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
        # Independent of the module walk: the last file is one that defines `fn <test>` (git grep), or
        # for the Python case the module that defines its TestCase.
        for name, _, _, _, test in self.module.CASES:
            files = self.module.defining_files(self.module.ROOT, test)
            with self.subTest(name=name, files=files):
                if test.startswith("python:"):
                    self.assertEqual(files, ["scripts/ios/test_p12_oracle.py"])
                    self.assertIn("class BootResetHoldTests(", (ROOT / files[0]).read_text())
                    continue
                function = test.split("::")[-1]
                self.assertRegex((ROOT / files[-1]).read_text(), rf"\bfn {re.escape(function)}\b")
                self.assertTrue(all((ROOT / path).is_file() for path in files))

    def test_a_test_file_away_from_the_source_selects_the_cases_it_defines(self):
        # The B1 reproductions: before this rule each of these selected no case.
        for path, expected in (
            ("crates/yebisu/src/palette/tests/input.rs",
             ["M-CLOSE-focus", "M-F5-escape", "M-F5-terminal-focus", "M-F3-navigate", "M-F4-duplicate", "M-F4-open",
              "M-F12-settings-close", "M-F3-scroll", "M-F10-return"]),
            ("crates/yebisu/src/action_tests.rs", ["M-F5-close-press"]),
            ("crates/yebisu/src/native_menus_palette_tests.rs", ["M-F8-palette"]),
            ("scripts/ios/test_p12_oracle.py", ["M-P12-geometry-window"]),
            # A test module named X_tests (input::hold_tests, SH1-420) away from input_tests.rs.
            ("crates/yebisu/src/input_hold_tests.rs", ["M-SH1-420-off", "M-SH1-420-fence", "M-SH1-420-scope"]),
            ("crates/yebisu/src/native_menus_tests.rs",
             ["M-F8-palette", "availability", "duplicate-dispatch", "recognition-filter", "settings-availability",
              "effective-mask", "menu-focus", "M-E0"]),
        ):
            with self.subTest(path=path):
                self.assertEqual(self.module.select([path]), expected)

    def test_a_shared_test_helper_selects_the_cases_whose_tests_use_it(self):
        # Review M1 of PR #319: palette/tests/support.rs selected no case. Every palette::tests case,
        # M-F8-palette (native_menus_palette_tests.rs calls crate::palette::tests::support::connected) and
        # every input::hold_tests case (input_hold_tests.rs imports palette::tests::support, SH1-420) use it.
        expected = [name for name, *_, test in self.module.CASES
                    if test.startswith(("palette::tests::", "input::hold_tests::")) or name == "M-F8-palette"]
        self.assertEqual(len(expected), 54)
        self.assertEqual(self.module.select(["crates/yebisu/src/palette/tests/support.rs"]), expected)
        self.assertEqual(self.module.select(["crates/yebisu/src/shell/host_menus_tests/support.rs"]),
                         ["menu-scope-host-space"])
        for path in ("crates/yebisu/src/settings_pages/tests/support.rs", "crates/yebisu/src/hosts/test_support.rs",
                     "crates/yebisu/src/host_settings/test_support.rs", "crates/yebisu/src/terminal_links.rs"):
            with self.subTest(path=path):
                self.assertEqual(self.module.select([path]), [])
        # A mock built only for tests and the Simulator is a helper too (answer 1 of task 9b300954581f4554).
        self.assertEqual(len(self.module.select(["crates/yebisu/src/mock_peer.rs"])), 62)
        self.assertIn("M-F5-close-press", self.module.select(["crates/yebisu/src/mock_peer.rs"]))

    def test_unrelated_paths_select_nothing(self):
        self.assertEqual(self.module.select(["docs/p12-keyless-menus.md", "crates/yebisu/src/find/search.rs",
                                             "crates/yebisu/src/apps.rs", "crates/yebisu/src/palette/tests/inputs.rs",
                                             "scripts/ios/test_p12_mutations.py", "crates/yebisu/src/main.rs", ""]), [])

    def test_the_script_the_oracle_or_the_resolver_selects_every_case(self):
        for path in self.module.FULL_SET_FILES:
            with self.subTest(path=path):
                self.assertIsNone(self.module.select([path]))
        self.assertEqual(self.module.FULL_SET_FILES, ("scripts/ios/p12-mutations.py", "scripts/ios/p12-oracle.py",
                                                      "scripts/ios/named_test_files.py"))

    def test_the_python_case_resolves_to_the_oracle(self):
        self.assertEqual(self.module.case_files("M-P12-geometry-window", "../../../scripts/ios/p12-oracle.py"),
                         ["scripts/ios/p12-oracle.py"])

    def test_list_and_files_name_every_case_and_existing_file(self):
        self.assertEqual(main(self.module, "--list").split(), self.names)
        files = main(self.module, "--files").split()
        self.assertIn("scripts/ios/p12-oracle.py", files)
        self.assertIn("crates/yebisu/src/settings_sheet.rs", files)  # an EXTRA_EDITS file
        self.assertTrue(all((ROOT / path).is_file() for path in files), files)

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
        self.assertIn("all 67 source anchors occur exactly once", main(self.module, "--check-anchors"))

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


class FakeRun:
    """Two cases on a temporary source tree, with `run` faked; no build."""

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


class RunOrder(FakeRun, unittest.TestCase):
    """A1: every baseline first, one build and run per mutation, a byte check of each restore, and one
    final batch on the restored source."""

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


class HeadChecked(FakeRun, unittest.TestCase):
    """Review L6 of PR #319: the HEAD_CHECKED cases' source must equal HEAD before the baseline, before the
    mutation and after the restore. `git show HEAD:` is faked by HEAD below; no build."""

    def setUp(self):
        super().setUp()
        self.head = dict(self.originals)
        self.module.head_bytes = lambda filename: self.head[filename].encode()
        self.module.HEAD_CHECKED = {"first"}

    def test_the_two_cases_stay_head_checked(self):
        module = load()
        self.assertEqual(module.HEAD_CHECKED, {"M-F11-stale-ticket", "M-F9-inline"})
        self.assertLessEqual(module.HEAD_CHECKED, {case[0] for case in module.CASES})

    def test_a_source_equal_to_head_runs_the_whole_order(self):
        self.module.main([])
        self.assertEqual([name for name, _ in self.calls],
                         ["first-baseline", "second-baseline", "first", "second", "first-restored", "second-restored"])

    def test_a_source_that_differs_from_head_stops_before_any_baseline(self):
        self.head["a.rs"] = "fn a() { 9 }\n"
        with self.assertRaises(SystemExit) as raised:
            self.module.main([])
        self.assertEqual(str(raised.exception), "first: source differs from HEAD before mutation")
        self.assertEqual(self.calls, [])

    def test_the_mutation_refuses_a_source_that_differs_from_head(self):
        self.head["a.rs"] = "fn a() { 9 }\n"
        self.module.OUT.mkdir()
        with self.assertRaises(SystemExit) as raised:
            self.module.mutate(*self.module.CASES[0])
        self.assertEqual(str(raised.exception), "first: source differs from HEAD before mutation")
        self.assertEqual((self.calls, self.sources()), ([], self.originals))

    def test_a_head_that_moved_during_the_mutation_fails_after_the_restore(self):
        def moving_head(name, test):
            if name == "first":
                self.head["a.rs"] = "fn a() { 9 }\n"
            return self.fake_run(name, test)
        self.module.run = moving_head
        with self.assertRaises(SystemExit) as raised:
            self.module.main([])
        self.assertEqual(str(raised.exception), "first: source differs from HEAD after restoration")
        self.assertEqual(self.sources(), self.originals)
        self.assertFalse((self.module.OUT / "verdict.json").exists())


class Shards(unittest.TestCase):
    """--shard K/N: file-based shards that together hold every case exactly once."""

    def setUp(self):
        self.module = load()

    def test_four_shards_cover_every_case_once_and_keep_each_file_together(self):
        shards = [self.module.shard(self.module.CASES, index, 4) for index in range(1, 5)]
        names = [case[0] for part in shards for case in part]
        self.assertEqual(sorted(names), sorted(case[0] for case in self.module.CASES))
        self.assertEqual(len(names), len(set(names)))
        self.assertEqual([len(part) for part in shards], [17, 17, 17, 16])
        owners = {}
        for index, part in enumerate(shards):
            for case in part:
                owners.setdefault(case[1], set()).add(index)
        self.assertTrue(all(len(owner) == 1 for owner in owners.values()), owners)

    def test_one_shard_holds_every_selected_case_in_order(self):
        selected = [case for case in self.module.CASES if case[1] == "actions.rs"]
        self.assertEqual(self.module.shard(selected, 1, 1), selected)

    def test_the_cli_runs_only_its_shard(self):
        ran = []
        self.module.stale_anchors = lambda: []
        self.module.OUT = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.module.OUT)
        self.module.run = lambda name, test: ran.append(name) or (1, "")
        with self.assertRaises(SystemExit):
            main(self.module, "--shard", "1/4")
        first = self.module.shard(self.module.CASES, 1, 4)[0][0]
        self.assertEqual(ran, [first + "-baseline"])

    def test_bad_shards_refuse(self):
        self.module.run = lambda *_: self.fail("a bad shard ran a test")
        for value, message in (("5/4", "shard 5/4 is out of range"), ("0/4", "shard 0/4 is out of range"),
                               ("x", "usage: p12-mutations.py --shard K/N [CASE ...]")):
            with self.subTest(value=value), self.assertRaises(SystemExit) as raised:
                main(self.module, "--shard", value)
            self.assertEqual(str(raised.exception), message)


class PullRequestShards(unittest.TestCase):
    """--shards (owner decision 2026-12-05): a pull request's selection of more than 16 cases splits into
    the fewest file-based shards, at most four, of 16 cases or fewer; 16 or fewer stay one job."""

    def setUp(self):
        self.module = load()

    def cases(self, *files):
        names = self.module.select([f"crates/yebisu/src/{path}" for path in files])
        return [case for case in self.module.CASES if case[0] in names]

    def partition(self, cases):
        count = self.module.shard_count(cases)
        return [self.module.shard(cases, index, count) for index in range(1, count + 1)]

    def test_the_threshold_is_one_full_shard_and_the_cap_is_the_nightly_four(self):
        self.assertEqual((self.module.SHARD_LIMIT, self.module.MAX_SHARDS), (16, 4))
        # 16 was one shard's share of the 64 cases when the threshold was set; the 67 cases since SH1-420
        # still split into the four shards of a full run, the largest one case over the threshold.
        full = self.partition(self.module.CASES)
        self.assertEqual([len(part) for part in full], [17, 17, 17, 16])

    def test_sixteen_selected_cases_or_fewer_stay_one_job(self):
        for files in (("app.rs", "palette/model.rs"), ("app.rs", "terminal_controls.rs"),
                      ("palette/view.rs", "palette/tests/input.rs"), ("shell/host_menus.rs",), ("app.rs",)):
            with self.subTest(files=files):
                cases = self.cases(*files)
                self.assertLessEqual(len(cases), 16)
                self.assertEqual(self.module.shard_count(cases), 1)
                self.assertEqual(main(self.module, "--shards", *(case[0] for case in cases)), "[1]\n")
        self.assertEqual(len(self.cases("app.rs", "palette/model.rs")), 16, "positive control: exactly 16")

    def test_seventeen_selected_cases_or_more_split_into_the_fewest_shards_of_sixteen_or_fewer(self):
        for files, size, matrix, sizes in (
            (("palette/controller.rs",), 17, "[1,2]", [16, 1]),
            (("actions.rs", "app.rs"), 17, "[1,2]", [12, 5]),
            (("palette/tests/support.rs",), 54, "[1,2,3,4]", [15, 13, 13, 13]),
            (("mock_peer.rs",), 62, "[1,2,3,4]", [16, 16, 15, 15]),
            (("qa_ax_peer.rs",), 63, "[1,2,3,4]", [16, 16, 16, 15]),
        ):
            with self.subTest(files=files):
                cases = self.cases(*files)
                self.assertEqual(len(cases), size)
                self.assertEqual(main(self.module, "--shards", *(case[0] for case in cases)), matrix + "\n")
                self.assertEqual([len(part) for part in self.partition(cases)], sizes)
        for size, sizes in ((17, [9, 8]), (32, [16, 16]), (33, [11, 11, 11]), (40, [15, 13, 12]),
                            (48, [16, 16, 16]), (49, [16, 11, 11, 11]), (64, [16, 16, 16, 16])):
            with self.subTest(size=size):
                self.assertEqual([len(part) for part in self.partition(self.module.CASES[:size])], sizes)

    def test_the_count_is_the_fewest_whose_largest_shard_holds_sixteen_or_fewer(self):
        # 32 cases fit two shards of 16; 33 do not, and 54 (palette/tests/support.rs) need four, not three.
        for cases in (self.module.CASES[:17], self.module.CASES[:32], self.module.CASES[:33],
                      self.module.CASES[:40], self.cases("palette/tests/support.rs"), self.cases("palette/controller.rs")):
            with self.subTest(size=len(cases)):
                count = self.module.shard_count(cases)
                largest = lambda n: max(len(self.module.shard(cases, index, n)) for index in range(1, n + 1))
                self.assertLessEqual(largest(count), 16)
                self.assertGreater(largest(count - 1), 16)

    def test_every_selected_case_lands_in_exactly_one_non_empty_shard_with_its_file(self):
        selections = [self.cases("palette/controller.rs"), self.cases("actions.rs", "app.rs"),
                      self.cases("palette/tests/support.rs"), self.cases("mock_peer.rs"), self.cases("qa_ax_peer.rs"),
                      *(self.module.CASES[:size] for size in range(17, len(self.module.CASES) + 1))]
        for cases in selections:
            with self.subTest(size=len(cases), first=cases[0][0]):
                parts = self.partition(cases)
                names = [case[0] for part in parts for case in part]
                self.assertEqual(sorted(names), sorted(case[0] for case in cases))
                self.assertEqual(len(names), len(set(names)))
                self.assertTrue(all(parts), "no empty shard")
                owners = {}
                for index, part in enumerate(parts):
                    for case in part:
                        owners.setdefault(case[1], set()).add(index)
                self.assertTrue(all(len(owner) == 1 for owner in owners.values()), owners)

    def test_the_cli_refuses_no_case_or_an_unknown_case(self):
        with self.assertRaises(SystemExit) as raised:
            main(self.module, "--shards")
        self.assertEqual(str(raised.exception), "usage: p12-mutations.py --shards CASE ...")
        with self.assertRaises(SystemExit) as raised:
            main(self.module, "--shards", "M-E0", "M-nope")
        self.assertEqual(str(raised.exception), "unknown mutation(s): ['M-nope']")


class Verdict(unittest.TestCase):
    """--verdict: the union of the shards' verdict.json against the expected set. Each of the five failures
    (missing, extra, duplicated, surviving, not restored) has its own negative control."""

    HEAD = "a" * 40

    def setUp(self):
        self.module = load()
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.names = [case[0] for case in self.module.CASES]
        self.shards = [[case[0] for case in self.module.shard(self.module.CASES, index, 4)] for index in range(1, 5)]

    def write(self, shards, **override):
        for index, names in enumerate(shards, 1):
            directory = self.root / f"p12-mutation-evidence-{index}"
            directory.mkdir(exist_ok=True)
            mutations = [{"mutation": name, "assertion_failed": True, "restored_bytes_equal": True,
                          "restored_pass": True, **override.get(name, {})} for name in names]
            (directory / "verdict.json").write_text(json.dumps({"head": self.HEAD, "mutations": mutations}))

    def check(self, *names):
        return main(self.module, "--verdict", str(self.root), "--head", self.HEAD, *names)

    def assert_fails(self, expected, *names):
        with self.assertRaises(SystemExit) as raised:
            self.check(*names)
        self.assertIn(expected, str(raised.exception))

    def test_four_complete_shards_pass(self):
        self.write(self.shards)
        self.assertIn("all 67 expected cases killed and restored exactly once", self.check())

    def test_a_missing_shard_fails(self):
        self.write(self.shards[:3])
        self.assert_fails(f"{self.shards[3][0]}: missing (no shard reported it)")

    def test_an_extra_case_fails_a_changed_case_run(self):
        self.write([["M-E0", "M-E1"]])
        self.assert_fails("M-E1: not expected in this run", "M-E0")
        self.write([["M-E0"]])
        self.assertIn("all 1 expected cases", self.check("M-E0"))

    def test_a_duplicated_case_fails(self):
        self.write([*self.shards[:3], self.shards[3] + [self.shards[0][0]]])
        self.assert_fails(f"{self.shards[0][0]}: reported more than once")

    def test_a_surviving_case_fails(self):
        self.write(self.shards, **{"M-E0": {"assertion_failed": False}})
        self.assert_fails("M-E0: survived")

    def test_a_case_not_restored_fails(self):
        for field in ("restored_pass", "restored_bytes_equal"):
            with self.subTest(field=field):
                self.write(self.shards, **{"M-H1": {field: False}})
                self.assert_fails("M-H1: not restored")

    def test_a_verdict_of_another_commit_fails(self):
        self.write(self.shards)
        with self.assertRaises(SystemExit) as raised:
            main(self.module, "--verdict", str(self.root), "--head", "b" * 40)
        self.assertIn("verdicts name commits", str(raised.exception))

    def test_no_verdict_at_all_fails(self):
        self.assert_fails("missing (no shard reported it)")


class ShardedPartialVerdict(unittest.TestCase):
    """--verdict with --shards and --result for a pull request whose selection is sharded: the union of the
    shards must be exactly the selected cases, every shard of the matrix must report once, and the shard
    jobs must have succeeded. Each failure has its own negative control against a passing run."""

    HEAD = "a" * 40

    def setUp(self):
        self.module = load()
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        # palette/controller.rs selects 17 cases: two shards, 16 and 1.
        self.selected = self.module.select(["crates/yebisu/src/palette/controller.rs"])
        cases = [case for case in self.module.CASES if case[0] in self.selected]
        self.matrix = json.loads(main(self.module, "--shards", *self.selected))
        self.assertEqual(self.matrix, [1, 2])
        self.shards = [[case[0] for case in self.module.shard(cases, index, 2)] for index in self.matrix]

    def write(self, shards, labels=None, head=None, **override):
        for index, names in enumerate(shards, 1):
            directory = self.root / f"p12-mutation-evidence-{index}"
            directory.mkdir(exist_ok=True)
            mutations = [{"mutation": name, "assertion_failed": True, "restored_bytes_equal": True,
                          "restored_pass": True, **override.get(name, {})} for name in names]
            label = labels[index - 1] if labels else f"{index}/{len(shards)}"
            (directory / "verdict.json").write_text(json.dumps({"head": head or self.HEAD, "shard": label,
                                                                "mutations": mutations}))

    def check(self, shards="[1,2]", result="success", names=None):
        return main(self.module, "--verdict", str(self.root), "--head", self.HEAD, "--shards", shards,
                    "--result", result, *(self.selected if names is None else names))

    def assert_fails(self, expected, **kwargs):
        with self.assertRaises(SystemExit) as raised:
            self.check(**kwargs)
        self.assertIn(expected, str(raised.exception))

    def test_two_complete_shards_of_the_selection_pass(self):
        self.write(self.shards)
        self.assertIn("all 17 expected cases killed and restored exactly once", self.check())

    def test_a_cancelled_shard_fails(self):
        self.write(self.shards[:1])
        self.assert_fails("shard 2/2: no verdict (the shard failed, was cancelled or uploaded nothing)",
                          result="cancelled")
        self.assert_fails(f"{self.shards[1][0]}: missing (no shard reported it)", result="cancelled")
        self.assert_fails("the p12-mutations shard jobs ended 'cancelled', not 'success'", result="cancelled")

    def test_a_failed_shard_fails_even_when_every_case_reported(self):
        self.write(self.shards)
        self.assert_fails("the p12-mutations shard jobs ended 'failure', not 'success'", result="failure")

    def test_a_shard_that_moved_its_cases_elsewhere_fails(self):
        # Shard 2's case reported by shard 1; the union is complete but shard 2 gave no verdict.
        self.write([self.shards[0] + self.shards[1]], labels=["1/2"])
        self.assert_fails("shard 2/2: no verdict")

    def test_a_shard_of_another_matrix_or_reported_twice_fails(self):
        self.write(self.shards, labels=["1/2", "1/2"])
        self.assert_fails("shard 1/2: reported more than once")
        self.write(self.shards, labels=["1/4", "2/4"])
        self.assert_fails("shard 1/4: not in the matrix [1, 2]")

    def test_a_missing_case_fails(self):
        self.write([self.shards[0][1:], self.shards[1]])
        self.assert_fails(f"{self.shards[0][0]}: missing (no shard reported it)")

    def test_a_case_outside_the_selection_fails(self):
        self.write([self.shards[0], self.shards[1] + ["M-E0"]])
        self.assert_fails("M-E0: not expected in this run")

    def test_a_duplicated_case_fails(self):
        self.write([self.shards[0], self.shards[1] + [self.shards[0][0]]])
        self.assert_fails(f"{self.shards[0][0]}: reported more than once")

    def test_a_surviving_case_fails(self):
        self.write(self.shards, **{self.shards[1][0]: {"assertion_failed": False}})
        self.assert_fails(f"{self.shards[1][0]}: survived")

    def test_a_case_not_restored_fails(self):
        for field in ("restored_pass", "restored_bytes_equal"):
            with self.subTest(field=field):
                self.write(self.shards, **{self.shards[0][3]: {field: False}})
                self.assert_fails(f"{self.shards[0][3]}: not restored")

    def test_a_verdict_of_another_commit_fails(self):
        self.write(self.shards)
        (self.root / "p12-mutation-evidence-2" / "verdict.json").write_text(json.dumps(
            {"head": "b" * 40, "shard": "2/2", "mutations": [
                {"mutation": name, "assertion_failed": True, "restored_bytes_equal": True, "restored_pass": True}
                for name in self.shards[1]]}))
        self.assert_fails("verdicts name commits")

    def test_a_bad_matrix_or_a_repeated_option_refuses(self):
        self.write(self.shards)
        for shards in ("[]", "[2]", "[1,3]", "[1,2,3,4,5]", "two", "{}"):
            with self.subTest(shards=shards):
                self.assert_fails("--shards must be a matrix [1] to [1,2,3,4]", shards=shards)
        with self.assertRaises(SystemExit) as raised:
            main(self.module, "--verdict", str(self.root), "--head", self.HEAD, "--head", self.HEAD)
        self.assertIn("usage: p12-mutations.py --verdict DIR", str(raised.exception))

    def test_a_full_run_checks_its_four_shards_the_same_way(self):
        shards = [[case[0] for case in self.module.shard(self.module.CASES, index, 4)] for index in range(1, 5)]
        self.write(shards)
        self.assertIn("all 67 expected cases",
                      main(self.module, "--verdict", str(self.root), "--head", self.HEAD, "--shards", "[1,2,3,4]",
                           "--result", "success"))
        (self.root / "p12-mutation-evidence-4" / "verdict.json").unlink()
        with self.assertRaises(SystemExit) as raised:
            main(self.module, "--verdict", str(self.root), "--head", self.HEAD, "--shards", "[1,2,3,4]",
                 "--result", "cancelled")
        self.assertIn("shard 4/4: no verdict", str(raised.exception))


if __name__ == "__main__":
    unittest.main()
