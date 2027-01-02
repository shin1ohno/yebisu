"""Exercise the change selector and GitHub API evidence gate from ci.yml."""

import copy
import contextlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import textwrap
import unittest
from unittest.mock import patch

from test_ci_sh1_152 import (NO_CASES, WORKFLOW, assert_real_selectors_pass, decisions, filter_outputs, load_script,
                             pr_areas, run_filter_step)


MACOS_JOBS = ("check-ios", "simulator-smoke", "edit-menu", "layout-smoke")
MUTATION_JOBS = ("p12-mutations", "layout-mutations")
# The unit tests: on Linux for every selected event, on macOS only after the merge. A pull request's evidence
# replaces neither, so MACOS_JOBS names neither.
TEST_JOBS = ("check-linux", "check-mac-tests")
JOBS = MACOS_JOBS + MUTATION_JOBS + TEST_JOBS
REPOSITORY = "shin1ohno/yebisu"
MAIN = "1" * 40
HEAD = "2" * 40
MERGE = "3" * 40
TREE = "4" * 40
OTHER_TREE = "5" * 40
RUN = 44703167170
RUN_LIST = f"actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
JOB_LIST = f"actions/runs/{RUN}/attempts/2/jobs?per_page=100"
LOG = "actions/jobs/3/logs"
CHECKOUT_STEP = f"Verify tested commit {MERGE}"

# A test that asserts only the p12 selection runs the real p12 selector with a layout selector that selects
# nothing (test_ci_sh1_152.NO_CASES), and a test that asserts only the layout selection the other way round: the
# other script's --select costs about half a second of CPU per run and selects cases the test never reads.
# OtherSelectorTests runs both real selectors on every path these tests use, and only() refuses a path missing
# from ONE_SELECTOR_PATHS, so a new path cannot skip that run.
ONE_SELECTOR_PATHS = (
    ".github/workflows/ci.yml", ".github/workflows/testflight.yml", "Cargo.lock", "crates/yebisu/src/actions.rs",
    "crates/yebisu/src/actions_tests.rs", "crates/yebisu/src/actions_tests/mask.rs", "crates/yebisu/src/actionsx.rs",
    "crates/yebisu/src/app.rs", "crates/yebisu/src/core/paste.rs", "crates/yebisu/src/core/screen.rs",
    "crates/yebisu/src/core/screening.rs", "crates/yebisu/src/find/search.rs", "crates/yebisu/src/mock_peer.rs",
    "crates/yebisu/src/native_menus.rs", "crates/yebisu/src/palette/controller.rs",
    "crates/yebisu/src/palette/controller_testsx.rs", "crates/yebisu/src/palette/model.rs",
    "crates/yebisu/src/palette/tests/input.rs", "crates/yebisu/src/palette/tests/support.rs",
    "crates/yebisu/src/palette/view.rs", "crates/yebisu/src/qa_ax_peer.rs", "crates/yebisu/src/settings_sheet.rs",
    "crates/yebisu/src/shell/footer.rs", "crates/yebisu/src/shell/footer_tests/hosts.rs",
    "crates/yebisu/src/shell/host_menus.rs", "crates/yebisu/src/shell/tab_row_tests.rs", "docs/ci-simulator.md",
    "justfile", "scripts/guarded.py", "scripts/ios/layout-mutations.py", "scripts/ios/named_test_files.py",
    "scripts/ios/p12-mutations.py", "scripts/ios/p12-oracle.py",
)


def only(job, changed, selectors=None):
    """The selector texts for a run that asserts only JOB's selection ("p12" or "layout"): SELECTORS, plus the
    other job's script replaced by one that selects nothing."""
    missing = sorted(set(changed) - set(ONE_SELECTOR_PATHS))
    if missing:
        raise AssertionError(f"add {missing} to ONE_SELECTOR_PATHS so OtherSelectorTests runs both real selectors on it")
    other = "layout-mutations.py" if job == "p12" else "p12-mutations.py"
    return {other: NO_CASES[other], **(selectors or {})}


class WorkflowSelectionTests(unittest.TestCase):
    def test_edit_menu_verifies_the_checkout_named_in_its_step_metadata(self):
        job = WORKFLOW.split("  edit-menu:\n", 1)[1].split("  simulator-smoke:\n", 1)[0]
        self.assertIn(
            "      - name: Verify tested commit ${{ github.sha }}\n"
            "        env:\n"
            "          EXPECTED_SHA: ${{ github.sha }}\n"
            '        run: test "$(git rev-parse HEAD)" = "$EXPECTED_SHA"\n',
            job,
        )

    def test_nightly_requests_every_job_and_bypasses_reuse(self):
        self.assertRegex(WORKFLOW, r"(?m)^    - cron: '0 18 \* \* \*'")
        self.assertIn("if: github.event_name == 'pull_request' || github.event_name == 'schedule'", WORKFLOW)
        self.assertIn("range=HEAD^..HEAD", WORKFLOW)
        self.assertIn("if: github.event_name == 'push' && github.ref == 'refs/heads/main'", WORKFLOW)
        with tempfile.TemporaryDirectory() as tmp:
            selected = decisions("schedule", ["docs/ci-simulator.md"], tmp, skipped_jobs=" ".join(MACOS_JOBS + MUTATION_JOBS))
        self.assertEqual(selected, dict.fromkeys(JOBS, True))

    def test_main_push_omits_only_the_jobs_named_by_evidence(self):
        # The push touches one of edit-menu's own files, so only the evidence decides here; a push outside
        # them skips edit-menu by its own rule (test_ci_sh1_152.PathFilterTests).
        for skipped_jobs in ("", "simulator-smoke", "check-ios edit-menu", "p12-mutations"):
            with self.subTest(skipped_jobs=skipped_jobs), tempfile.TemporaryDirectory() as tmp:
                selected = decisions("push", ["crates/yebisu/src/edit_menu.rs"], tmp, skipped_jobs=skipped_jobs)
                # A main push runs no mutation job (owner decision 2026-12-04), whatever the evidence says.
                expected = {name: name not in skipped_jobs.split() and name not in MUTATION_JOBS
                            for name in JOBS}
                self.assertEqual(selected, expected)
        self.assertIn("        continue-on-error: true\n        env:\n          GH_TOKEN:", WORKFLOW)
        self.assertIn("SKIPPED_JOBS: ${{ steps.reuse.outcome == 'success' && steps.reuse.outputs.jobs || '' }}", WORKFLOW)

    def test_p12_mutations_run_in_their_own_job_not_in_check(self):
        check = WORKFLOW.split("\n  check-ios:\n", 1)[1].split("\n  p12-mutations:\n", 1)[0]
        p12 = WORKFLOW.split("\n  p12-mutations:\n", 1)[1].split("\n  layout-smoke:\n", 1)[0]
        for text in ("- name: Native menu source mutations", "scripts/ios/p12-mutations.py",
                     "- name: Upload mutation evidence", "p12-mutation-evidence"):
            self.assertNotIn(text, check)
            self.assertEqual(p12.count(text), 1, text)
        self.assertIn("    needs: changes\n    if: needs.changes.outputs.p12-mutations == 'true'\n"
                      "    runs-on: ubuntu-24.04\n", p12)
        self.assertIn("p12-mutations: ${{ steps.filter.outputs.p12-mutations }}", WORKFLOW)
        self.assertIn("p12-cases: ${{ steps.filter.outputs.p12-cases }}", WORKFLOW)
        self.assertNotIn("decide p12-mutations", WORKFLOW)
        # The case names reach the script through the environment, never templated into the command.
        self.assertIn("      - name: Native menu source mutations\n        env:\n"
                      "          P12_CASES: ${{ needs.changes.outputs.p12-cases }}\n", p12)
        self.assertIn('        run: python3 scripts/ios/p12-mutations.py --shard "$SHARD" $P12_CASES\n', p12)
        steps = [line.strip() for line in p12.splitlines() if line.startswith("      - ")]
        self.assertEqual(steps[-3:], ["- name: Fetch", "- name: Native menu source mutations",
                                      "- name: Upload mutation evidence"])

    def test_the_unit_tests_run_on_linux_and_on_macos_after_the_merge(self):
        """Owner decision 2026-12-24: a pull request takes no macOS runner for the unit tests."""
        def body(name, following):
            return WORKFLOW.split(f"\n  {name}:\n", 1)[1].split(f"\n  {following}:\n", 1)[0]

        def commands(job):
            return re.findall(r"^        run: (just (?!guarded).*|python3 scripts/ios/.*)$", job, re.M)

        linux, check = body("check-linux", "check-ios"), body("check-ios", "check")
        mac_tests = body("check-mac-tests", "p12-mutations")
        self.assertEqual(commands(linux), ["just check", "just test"])
        self.assertEqual(commands(check), ["just lint-ios", "just test-mac-only", "python3 scripts/ios/qa-ax-ids-check.py"])
        self.assertEqual(commands(mac_tests), ["just test"])
        # Without `needs: changes` the condition is always false, and a skipped job looks like a passed one.
        for name, text, condition, runner in (
                ("check-linux", linux, "", "ubuntu-24.04"), ("check-ios", check, "", "xcode-27"),
                ("check-mac-tests", mac_tests, "github.event_name != 'pull_request' && ", "xcode-27")):
            self.assertTrue(text.startswith(
                f"    needs: changes\n    if: {condition}needs.changes.outputs.{name} == 'true'\n    runs-on: {runner}\n"), name)
        caches = ["if: github.event_name != 'pull_request'", "if: github.event_name == 'pull_request'"]
        for text, conditions in ((linux, []), (check, caches), (mac_tests, caches)):
            self.assertEqual([line.strip() for line in text.splitlines() if re.match(r"      (- |  )if:", line)], conditions)
            self.assertEqual(text.count("          ref: ${{ github.event.pull_request.head.sha || github.sha }}\n"), 1)
        for job in (linux, check, mac_tests):
            self.assertNotIn("continue-on-error", job)
        for name in ("check-ios", *TEST_JOBS):
            self.assertIn(f"      {name}: ${{{{ steps.filter.outputs.{name} }}}}\n", WORKFLOW)

    def test_check_passes_only_when_both_parts_passed_or_were_left_out(self):
        verdict = WORKFLOW.split("\n  check:\n", 1)[1].split("\n  # The unit tests on macOS", 1)[0]
        head, script = verdict.split("        run: |\n", 1)
        self.assertEqual(head, "    needs: [changes, check-linux, check-ios]\n    if: always()\n    runs-on: ubuntu-latest\n"
                               "    timeout-minutes: 5\n    permissions: {}\n    steps:\n"
                               "      - name: Both parts succeeded or were left out\n        env:\n"
                               "          NEEDS: ${{ toJSON(needs) }}\n")

        def passes(linux=("true", "success"), ios=("true", "success"), changes="success"):
            outputs = {name: value for name, value in (("check-linux", linux[0]), ("check-ios", ios[0])) if value is not None}
            needs = {"changes": {"result": changes, "outputs": outputs}, "check-linux": {"result": linux[1], "outputs": {}},
                     "check-ios": {"result": ios[1], "outputs": {}}}
            return subprocess.run(["bash", "-e", "-c", textwrap.dedent(script)], env={**os.environ, "NEEDS": json.dumps(needs)},
                                  capture_output=True).returncode == 0

        self.assertTrue(passes())
        self.assertTrue(passes(linux=("false", "skipped"), ios=("false", "skipped")))
        self.assertTrue(passes(ios=("false", "skipped")))  # A main push that reuses a pull request's check-ios.
        # Selected but not run, left out but run, and an output that `changes` never wrote.
        for part in ("linux", "ios"):
            for state in (("true", "failure"), ("true", "cancelled"), ("true", "skipped"), ("false", "failure"),
                          ("false", "success"), ("", "skipped"), (None, "skipped"), (None, "success")):
                with self.subTest(part=part, state=state):
                    self.assertFalse(passes(**{part: state}))
        for result in ("failure", "cancelled", "skipped"):
            self.assertFalse(passes(linux=("false", "skipped"), ios=("false", "skipped"), changes=result), result)

    def test_check_linux_is_selected_with_check_ios_on_a_pull_request(self):
        for path, expected in (("crates/yebisu/src/find/search.rs", True), ("clippy.toml", True),
                               ("scripts/tests/test_guarded.py", True), (".github/workflows/testflight-phone.yml", True),
                               (".github/workflows/bell-release.yml", True), ("docs/ci-simulator.md", False)):
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                selected = decisions("pull_request", [path], tmp)
                self.assertEqual((selected["check-ios"], selected["check-linux"], selected["check-mac-tests"]),
                                 (expected, expected, False))

    def test_a_reused_check_replaces_no_unit_test_job(self):
        with tempfile.TemporaryDirectory() as tmp:
            selected = decisions("push", ["crates/yebisu/src/find/search.rs"], tmp, skipped_jobs="check-ios")
        self.assertEqual((selected["check-ios"], selected["check-linux"], selected["check-mac-tests"]), (False, True, True))

    def test_layout_mutations_run_in_their_own_job_not_in_check(self):
        check = WORKFLOW.split("\n  check-ios:\n", 1)[1].split("\n  p12-mutations:\n", 1)[0]
        layout = WORKFLOW.split("\n  layout-mutations:\n", 1)[1].split("\n  p12-mutations-verdict:\n", 1)[0]
        for text in ("- name: Layout geometry source mutations", "scripts/ios/layout-mutations.py",
                     "- name: Upload layout mutation evidence", "layout-mutation-evidence"):
            self.assertNotIn(text, check)
            self.assertEqual(layout.count(text), 1, text)
        self.assertIn("    needs: changes\n    if: needs.changes.outputs.layout-mutations == 'true'\n"
                      "    runs-on: ubuntu-24.04\n", layout)
        self.assertIn("layout-mutations: ${{ steps.filter.outputs.layout-mutations }}", WORKFLOW)
        self.assertIn("layout-cases: ${{ steps.filter.outputs.layout-cases }}", WORKFLOW)
        self.assertIn("      - name: Layout geometry source mutations\n        env:\n"
                      "          LAYOUT_CASES: ${{ needs.changes.outputs.layout-cases }}\n"
                      "        run: python3 scripts/ios/layout-mutations.py $LAYOUT_CASES\n", layout)
        self.assertIn("      - name: Upload layout mutation evidence\n        if: always()\n", layout)
        steps = [line.strip() for line in layout.splitlines() if line.startswith("      - ")]
        self.assertEqual(steps[-3:], ["- name: Fetch", "- name: Layout geometry source mutations",
                                      "- name: Upload layout mutation evidence"])

    def test_pr_layout_mutations_run_the_cases_of_the_touched_files(self):
        for path, cases in (
            ("crates/yebisu/src/shell/footer.rs", "l2b-footer-hosts l2b-herdr2-new-space l2b-footer-settings"),
            ("crates/yebisu/src/shell/footer_tests/hosts.rs", "l2b-footer-hosts l2b-herdr2-new-space l2b-footer-settings"),
            ("crates/yebisu/src/shell/tab_row_tests.rs", "l2a-close-hit"),
            ("crates/yebisu/src/core/screen.rs", None),
        ):
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                outputs, _ = filter_outputs("pull_request", [path], tmp, selectors=only("layout", [path]))
                self.assertEqual(outputs["layout-mutations"], "true")
                if cases is not None:
                    self.assertEqual(outputs["layout-cases"], cases)
                else:
                    self.assertEqual(len(outputs["layout-cases"].split()), 2)
        # The build inputs and the workflow no longer select any case; only the script itself selects every case.
        unrelated = ["docs/ci-simulator.md", "crates/yebisu/src/core/screening.rs", "crates/yebisu/src/settings_sheet.rs",
                     "crates/yebisu/src/core/paste.rs", "scripts/ios/p12-mutations.py", ".github/workflows/testflight.yml",
                     ".github/workflows/ci.yml", "Cargo.lock", "scripts/guarded.py", "justfile"]
        with tempfile.TemporaryDirectory() as tmp:
            outputs, _ = filter_outputs("pull_request", unrelated, tmp, selectors=only("layout", unrelated))
        self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]), ("false", ""))
        script = ["scripts/ios/layout-mutations.py", "docs/ci-simulator.md"]
        with tempfile.TemporaryDirectory() as tmp:
            outputs, _ = filter_outputs("pull_request", script, tmp, selectors=only("layout", script))
        self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]), ("true", ""))

    def test_layout_mutations_run_every_case_at_night_and_on_dispatch_and_none_on_a_main_push(self):
        for event, expected in (("schedule", ("true", "")), ("workflow_dispatch", ("true", "")), ("push", ("false", ""))):
            with self.subTest(event=event), tempfile.TemporaryDirectory() as tmp:
                outputs, _ = filter_outputs(event, ["crates/yebisu/src/shell/footer.rs"], tmp)
                self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]), expected)
        with tempfile.TemporaryDirectory() as tmp:
            outputs, _ = filter_outputs("pull_request", ["docs/ci-simulator.md"], tmp, invalid_diff=True)
        self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]), ("true", ""))

    def test_every_pull_request_checks_every_layout_anchor_in_the_changes_job(self):
        changes = WORKFLOW.split("\n  changes:\n", 1)[1].split("\n  commit-subjects:\n", 1)[0]
        step = changes.split("      - name: Mutation source anchors\n        if: github.event_name == 'pull_request'\n", 1)[1]
        self.assertIn("python3 scripts/ios/layout-mutations.py --check-anchors", step)

    def test_missing_pr_diff_runs_check_and_every_mutation(self):
        with tempfile.TemporaryDirectory() as tmp:
            selected = decisions("pull_request", ["docs/ci-simulator.md"], tmp, invalid_diff=True)
        self.assertEqual(selected, {"check-ios": True, "check-linux": True, "check-mac-tests": False,
                                    "simulator-smoke": False, "edit-menu": False, "layout-smoke": False,
                                    "p12-mutations": True, "layout-mutations": True})

    def test_test_only_paths_are_in_the_applicable_simulator_areas(self):
        table = (("crates/yebisu/src/find/settle_tests.rs", False),
                 ("crates/yebisu/src/layout/tests.rs", True),
                 ("scripts/ios/smoke-qa/Tests/SmokeQA.swift", True))
        # Only the areas and the Simulator outputs are asserted, so the per-path runs select with NO_CASES; the
        # real selector scripts run once on all three paths (as in test_ci_sh1_152.PathFilterTests).
        assert_real_selectors_pass(self, *(path for path, _ in table), areas={"edit-menu", "simulator-smoke"})
        for path, edit_menu in table:
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                selected, areas = pr_areas([path], tmp, selectors=NO_CASES)
                self.assertIn("simulator-smoke", areas)
                self.assertEqual("edit-menu" in areas, edit_menu)
                self.assertFalse(selected["simulator-smoke"] or selected["edit-menu"])


def p12_selection(event, changed, *, invalid_diff=False):
    """The filter's p12-mutations decision and its case list."""
    with tempfile.TemporaryDirectory() as tmp:
        outputs, _ = filter_outputs(event, changed, tmp, invalid_diff=invalid_diff, selectors=only("p12", changed))
    return outputs["p12-mutations"], outputs["p12-cases"]


def p12_cases():
    """(name, source file, EXTRA_EDITS files) of every case, from the script itself."""
    module = load_script("p12-mutations.py")
    return [(name, filename, [extra[0] for extra in module.EXTRA_EDITS.get(name, [])])
            for name, filename, _, _, _ in module.CASES]


class P12SelectionTests(unittest.TestCase):
    """Owner decision 2026-12-04: P12 mutations leave the pull request gate. A pull request runs the
    cases its diff touches, the full set when the diff is unavailable or the script or its oracle
    changes; a main push runs none; the nightly run and a manual dispatch run every case."""

    def test_nightly_and_manual_runs_select_every_case(self):
        for event in ("schedule", "workflow_dispatch"):
            with self.subTest(event=event):
                self.assertEqual(p12_selection(event, ["docs/ci-simulator.md"]), ("true", ""))

    def test_a_pull_request_runs_exactly_the_cases_of_the_files_it_touches(self):
        expected = [name for name, filename, extra in p12_cases()
                    if "palette/controller.rs" in (filename, *extra)]
        primary = [name for name, filename, _ in p12_cases() if filename == "palette/controller.rs"]
        self.assertEqual(len(primary), 16, "positive control: palette/controller.rs holds 16 cases")
        # M-F12-settings-close mutates palette/view.rs and also edits palette/controller.rs (EXTRA_EDITS).
        self.assertEqual(sorted(set(expected) - set(primary)), ["M-F12-settings-close"])
        selected, cases = p12_selection("pull_request", ["crates/yebisu/src/palette/controller.rs"])
        self.assertEqual((selected, cases.split()), ("true", expected))

    def test_a_test_file_beside_the_source_selects_its_cases(self):
        actions = [name for name, filename, _ in p12_cases() if filename == "actions.rs"]
        self.assertEqual(len(actions), 5)
        for path in ("crates/yebisu/src/actions_tests.rs", "crates/yebisu/src/actions_tests/mask.rs"):
            with self.subTest(path=path):
                self.assertEqual(p12_selection("pull_request", [path]), ("true", " ".join(actions)))

    def test_a_pull_request_outside_every_case_runs_none(self):
        for paths in (["docs/ci-simulator.md"], ["crates/yebisu/src/find/search.rs", ".github/workflows/ci.yml"],
                      ["crates/yebisu/src/actionsx.rs", "crates/yebisu/src/palette/controller_testsx.rs"]):
            with self.subTest(paths=paths):
                self.assertEqual(p12_selection("pull_request", paths), ("false", ""))

    def test_a_change_to_the_script_or_its_oracle_runs_every_case(self):
        for path in ("scripts/ios/p12-mutations.py", "scripts/ios/p12-oracle.py", "scripts/ios/named_test_files.py"):
            with self.subTest(path=path):
                self.assertEqual(p12_selection("pull_request", [path, "crates/yebisu/src/app.rs"]), ("true", ""))

    def test_a_pull_request_that_changes_only_a_case_test_runs_that_case(self):
        """Review B1 of PR #319: a diff of only the file that defines a case's named test runs the case."""
        for path, p12, layout in (
            ("crates/yebisu/src/palette/tests/input.rs",
             "M-CLOSE-focus M-F5-escape M-F5-terminal-focus M-F3-navigate M-F4-duplicate M-F4-open "
             "M-F12-settings-close M-F3-scroll M-F10-return", None),
            ("scripts/ios/test_p12_oracle.py", "M-P12-geometry-window", None),
            ("crates/yebisu/src/layout/tests/minimum.rs", None, "minimum-206"),
            ("crates/yebisu/src/palette/tests/model.rs",
             "M-F2-fold M-F12-count M-F1-rank M-F2-search", "l6-catalog-filter"),
        ):
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                outputs, _ = filter_outputs("pull_request", [path], tmp)
                self.assertEqual((outputs["p12-mutations"], outputs["p12-cases"]),
                                 ("true", p12) if p12 else ("false", ""))
                self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]),
                                 ("true", layout) if layout else ("false", ""))

    def test_a_pull_request_that_changes_only_a_shared_test_helper_runs_the_cases_that_use_it(self):
        """Review M1 of PR #319: a diff of only a test helper file runs the cases whose tests use it."""
        for path, p12, layout in (
            ("crates/yebisu/src/settings_pages/tests/support.rs", None,
             "l1-input-options-saved l1-saved-after-write l1-toolbar-sheet-sync"),
            ("crates/yebisu/src/hosts/test_support.rs", None,
             "l2a-reconnect-condition l3-notification-target l8-status-less l8-error-order l8-new-space"),
            ("crates/yebisu/src/shell/host_menus_tests/support.rs", "menu-scope-host-space", "l6-long-press-match"),
        ):
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                outputs, _ = filter_outputs("pull_request", [path], tmp)
                self.assertEqual((outputs["p12-mutations"], outputs["p12-cases"]),
                                 ("true", p12) if p12 else ("false", ""))
                self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]),
                                 ("true", layout) if layout else ("false", ""))
        with tempfile.TemporaryDirectory() as tmp:
            outputs, _ = filter_outputs("pull_request", ["crates/yebisu/src/palette/tests/support.rs"], tmp)
        self.assertEqual(outputs["p12-mutations"], "true")
        # 50 palette::tests cases, M-F8-palette and the three input::hold_tests cases (SH1-420).
        self.assertEqual(len(outputs["p12-cases"].split()), 54)
        self.assertIn("M-F8-palette", outputs["p12-cases"].split())
        self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]), ("true", "l6-catalog-filter"))

    def test_a_pull_request_without_a_usable_diff_runs_every_case(self):
        self.assertEqual(p12_selection("pull_request", ["docs/ci-simulator.md"], invalid_diff=True), ("true", ""))

    def test_a_main_push_runs_no_case(self):
        for invalid_diff in (False, True):
            with self.subTest(invalid_diff=invalid_diff):
                self.assertEqual(p12_selection("push", ["crates/yebisu/src/palette/controller.rs",
                                                        "scripts/ios/p12-mutations.py"], invalid_diff=invalid_diff),
                                 ("false", ""))

    def test_every_pull_request_checks_every_anchor_in_the_changes_job(self):
        changes = WORKFLOW.split("\n  changes:\n", 1)[1].split("\n  commit-subjects:\n", 1)[0]
        self.assertIn("      - name: Mutation source anchors\n        if: github.event_name == 'pull_request'\n", changes)
        step = changes.split("      - name: Mutation source anchors\n", 1)[1]
        self.assertIn("python3 scripts/ios/p12-mutations.py --check-anchors", step)
        self.assertIn("    runs-on: ubuntu-latest\n", changes)


class P12ShardTests(unittest.TestCase):
    """Countermeasure 2 with the controller's answer (answer-1.md, 2026-12-04): every full p12 run is four
    file-based shards, a pull request's changed cases are one job, and a verdict job checks the union."""

    FULL = (("schedule", ["docs/ci-simulator.md"], {}), ("workflow_dispatch", ["docs/ci-simulator.md"], {}),
            ("pull_request", ["docs/ci-simulator.md"], {"invalid_diff": True}),
            ("pull_request", ["scripts/ios/p12-mutations.py"], {}), ("pull_request", ["scripts/ios/p12-oracle.py"], {}))

    def outputs(self, event, changed, **kwargs):
        with tempfile.TemporaryDirectory() as tmp:
            return filter_outputs(event, changed, tmp, selectors=only("p12", changed), **kwargs)[0]

    def test_every_full_run_trigger_gets_four_shards(self):
        for event, changed, kwargs in self.FULL:
            with self.subTest(event=event, changed=changed, **kwargs):
                outputs = self.outputs(event, changed, **kwargs)
                self.assertEqual((outputs["p12-mutations"], outputs["p12-cases"], outputs["p12-shards"]),
                                 ("true", "", "[1,2,3,4]"))

    def test_a_changed_case_pull_request_is_one_job(self):
        outputs = self.outputs("pull_request", ["crates/yebisu/src/shell/host_menus.rs"])
        self.assertEqual((outputs["p12-mutations"], outputs["p12-cases"], outputs["p12-shards"]),
                         ("true", "menu-scope-host-space", "[1]"))

    def test_a_pull_request_selecting_sixteen_cases_or_fewer_is_one_job(self):
        """Owner decision 2026-12-05: the threshold is 16 cases, one shard's share of a full run."""
        for paths, size in ((["crates/yebisu/src/app.rs", "crates/yebisu/src/palette/model.rs"], 16),
                            (["crates/yebisu/src/palette/view.rs", "crates/yebisu/src/palette/tests/input.rs"], 16),
                            (["crates/yebisu/src/app.rs"], 12)):
            with self.subTest(paths=paths):
                outputs = self.outputs("pull_request", paths)
                self.assertEqual((outputs["p12-mutations"], len(outputs["p12-cases"].split()), outputs["p12-shards"]),
                                 ("true", size, "[1]"))

    def test_a_pull_request_selecting_more_than_sixteen_cases_is_sharded(self):
        """Owner decision 2026-12-05: above 16 cases, the fewest file-based shards (at most four) of 16 or fewer."""
        for paths, size, shards in ((["crates/yebisu/src/palette/controller.rs"], 17, "[1,2]"),
                                    (["crates/yebisu/src/actions.rs", "crates/yebisu/src/app.rs"], 17, "[1,2]"),
                                    # Review M1 of PR #322: the whitelist's three-shard entry, from a real selection.
                                    (["crates/yebisu/src/palette/controller.rs", "crates/yebisu/src/app.rs",
                                      "crates/yebisu/src/palette/view.rs"], 36, "[1,2,3]"),
                                    (["crates/yebisu/src/palette/tests/support.rs"], 54, "[1,2,3,4]"),
                                    (["crates/yebisu/src/mock_peer.rs"], 62, "[1,2,3,4]"),
                                    (["crates/yebisu/src/qa_ax_peer.rs"], 63, "[1,2,3,4]")):
            with self.subTest(paths=paths), tempfile.TemporaryDirectory() as tmp:
                code, outputs, log = run_filter_step("pull_request", paths, tmp, selectors=only("p12", paths))
                self.assertEqual(code, 0, log)
                self.assertEqual((outputs["p12-mutations"], len(outputs["p12-cases"].split()), outputs["p12-shards"]),
                                 ("true", size, shards))
                self.assertIn(f"  p12-mutations: {size} cases in shards {shards}\n", log)

    def test_a_broken_shard_count_fails_the_step(self):
        source = (Path(__file__).with_name("p12-mutations.py")).read_text()
        for printed in ("[1,2,3,4,5]", "[2]", "", "[1, 2]"):
            broken = source.replace('        print(json.dumps(list(range(1, count + 1)), separators=(",", ":")))\n',
                                    f"        print({printed!r})\n", 1)
            self.assertNotEqual(broken, source)
            with self.subTest(printed=printed), tempfile.TemporaryDirectory() as tmp:
                changed = ["crates/yebisu/src/palette/controller.rs"]
                code, _, log = run_filter_step("pull_request", changed, tmp,
                                               selectors=only("p12", changed, {"p12-mutations.py": broken}))
                self.assertEqual(code, 1, log)
                self.assertIn(f"--shards printed '{printed}', not a matrix [1] to [1,2,3,4]", log)

    def test_the_job_runs_its_shard_without_failing_fast(self):
        p12 = WORKFLOW.split("\n  p12-mutations:\n", 1)[1].split("\n  layout-smoke:\n", 1)[0]
        self.assertIn("p12-shards: ${{ steps.filter.outputs.p12-shards }}", WORKFLOW)
        self.assertIn("    strategy:\n      fail-fast: false\n      matrix:\n"
                      "        shard: ${{ fromJSON(needs.changes.outputs.p12-shards) }}\n", p12)
        self.assertIn("          SHARD: ${{ matrix.shard }}/${{ strategy.job-total }}\n"
                      '        run: python3 scripts/ios/p12-mutations.py --shard "$SHARD" $P12_CASES\n', p12)
        self.assertIn("          name: p12-mutation-evidence-${{ matrix.shard }}\n", p12)
        self.assertIn("    timeout-minutes: 45\n", p12)

    def test_the_linux_jobs_that_build_install_the_same_packages(self):
        installs = re.findall(r"^      - name: Install Linux build dependencies\n(?:        .*\n)+", WORKFLOW, re.M)
        self.assertEqual((len(installs), len(set(installs))), (3, 1))
        self.assertEqual(WORKFLOW.count("    runs-on: ubuntu-24.04\n"), 3)

    def test_a_rerun_replaces_the_evidence_artifact_of_the_same_name(self):
        """Review L4 of PR #319: re-running a failed shard (or the layout job) uploads under the same name
        in the same run; upload-artifact@v4 refuses that without overwrite, and the verdict job would read
        the failed attempt's evidence."""
        p12 = WORKFLOW.split("\n  p12-mutations:\n", 1)[1].split("\n  layout-smoke:\n", 1)[0]
        layout = WORKFLOW.split("\n  layout-mutations:\n", 1)[1].split("\n  p12-mutations-verdict:\n", 1)[0]
        for job, name in ((p12, "p12-mutation-evidence-${{ matrix.shard }}"), (layout, "layout-mutation-evidence")):
            with self.subTest(name=name):
                upload = job.split("uses: actions/upload-artifact@v4\n", 1)[1]
                self.assertIn(f"        with:\n          name: {name}\n", upload)
                self.assertRegex(upload, r"^        with:\n(          .*\n)*          overwrite: true\n")

    def test_the_verdict_job_checks_every_shard_against_the_expected_cases(self):
        verdict = WORKFLOW.split("\n  p12-mutations-verdict:\n", 1)[1]
        self.assertTrue(verdict.startswith("    needs: [changes, p12-mutations]\n"
                                           "    if: always() && needs.changes.outputs.p12-mutations == 'true'\n"
                                           "    runs-on: ubuntu-latest\n"))
        self.assertIn("          pattern: p12-mutation-evidence-*\n          path: p12-evidence/\n", verdict)
        self.assertIn("          P12_CASES: ${{ needs.changes.outputs.p12-cases }}\n"
                      "          P12_SHARDS: ${{ needs.changes.outputs.p12-shards }}\n"
                      "          P12_RESULT: ${{ needs.p12-mutations.result }}\n", verdict)
        self.assertIn('        run: >-\n'
                      '          python3 scripts/ios/p12-mutations.py --verdict p12-evidence --head "$HEAD_SHA"\n'
                      '          --shards "$P12_SHARDS" --result "$P12_RESULT" $P12_CASES\n', verdict)
        self.assertNotIn("continue-on-error", verdict)


class RenameTests(unittest.TestCase):
    """Review L6 of PR #319: the changes job lists both sides of a rename (git diff --no-renames), so a
    file moved away from its old name still selects what the old name selects."""

    def test_a_pull_request_that_renames_a_case_file_runs_its_cases(self):
        with tempfile.TemporaryDirectory() as tmp:
            outputs, log = filter_outputs("pull_request", [], tmp, renamed={
                "crates/yebisu/src/shell/host_menus.rs": "crates/yebisu/src/shell/host_menus_moved.rs"})
        self.assertIn("  crates/yebisu/src/shell/host_menus.rs\n", log)
        self.assertEqual((outputs["p12-mutations"], outputs["p12-cases"]), ("true", "menu-scope-host-space"))
        self.assertEqual((outputs["layout-mutations"], outputs["layout-cases"]), ("true", "l6-long-press-match"))

    def test_a_main_push_that_renames_an_edit_menu_file_runs_edit_menu(self):
        with tempfile.TemporaryDirectory() as tmp:
            outputs, _ = filter_outputs("push", [], tmp, renamed={
                "scripts/ios/smoke-qa/Tests/EditMenuQA.swift": "docs/EditMenuQA.swift"})
        self.assertEqual(outputs["edit-menu"], "true")


class SelectorGuardTests(unittest.TestCase):
    """A broken --select can never mean "run nothing" (answer-1.md condition 3)."""

    def broken(self, printed):
        source = (Path(__file__).with_name("p12-mutations.py")).read_text()
        return source.replace('        print("all" if names is None else " ".join(names))\n',
                              f"        print({printed!r})\n", 1)

    def test_an_unknown_word_or_an_empty_selection_for_a_touched_target_fails_the_step(self):
        for printed, path, message in (
            ("al", "crates/yebisu/src/app.rs", "--select printed 'al', which is not a case name"),
            ("M-E0 ALL", "crates/yebisu/src/native_menus.rs", "--select printed 'ALL', which is not a case name"),
            ("", "crates/yebisu/src/palette/model.rs", "--select chose no case for a diff that touches a file a case edits"),
        ):
            with self.subTest(printed=printed), tempfile.TemporaryDirectory() as tmp:
                selectors = {"p12-mutations.py": self.broken(printed)}
                self.assertNotEqual(selectors["p12-mutations.py"], Path(__file__).with_name("p12-mutations.py").read_text())
                code, _, log = run_filter_step("pull_request", [path], tmp, selectors=only("p12", [path], selectors))
                self.assertEqual(code, 1, log)
                self.assertIn(message, log)

    def test_an_empty_selection_outside_every_target_skips_and_the_real_selector_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            code, outputs, log = run_filter_step("pull_request", ["docs/ci-simulator.md"], tmp,
                                                 selectors=only("p12", ["docs/ci-simulator.md"],
                                                                {"p12-mutations.py": self.broken("")}))
        self.assertEqual((code, outputs["p12-mutations"]), (0, "false"), log)
        with tempfile.TemporaryDirectory() as tmp:
            code, outputs, log = run_filter_step("pull_request", ["crates/yebisu/src/palette/model.rs"], tmp,
                                                 selectors=only("p12", ["crates/yebisu/src/palette/model.rs"]))
        self.assertEqual((code, outputs["p12-mutations"]), (0, "true"), log)

    def test_the_layout_selector_is_guarded_the_same_way(self):
        source = Path(__file__).with_name("layout-mutations.py").read_text()
        broken = source.replace('        print("all" if names is None else " ".join(names))\n', "        print('')\n", 1)
        self.assertNotEqual(broken, source)
        with tempfile.TemporaryDirectory() as tmp:
            code, _, log = run_filter_step("pull_request", ["crates/yebisu/src/shell/footer.rs"], tmp,
                                           selectors=only("layout", ["crates/yebisu/src/shell/footer.rs"],
                                                          {"layout-mutations.py": broken}))
        self.assertEqual(code, 1, log)
        self.assertIn("layout-mutations.py --select chose no case", log)


class OtherSelectorTests(unittest.TestCase):
    """Answer-2 of task 63785a49af7e4aeb: every path a one-selector test uses meets both real selectors here."""

    def test_both_real_selectors_accept_every_path_the_one_selector_tests_use(self):
        scripts = {"p12": load_script("p12-mutations.py"), "layout": load_script("layout-mutations.py")}
        # A script selects every case for a diff that changes one of its FULL_SET_FILES, before it looks at the
        # other paths, so the paths get one diff per set of scripts that run every case for them (review M3 of
        # PR #323): each path meets the case logic of every script whose FULL_SET_FILES do not hold it.
        diffs = {}
        for path in ONE_SELECTOR_PATHS:
            every = tuple(job for job, script in scripts.items() if path in script.FULL_SET_FILES)
            diffs.setdefault(every, []).append(path)
        self.assertEqual(sorted(diffs), [(), ("layout",), ("p12",), ("p12", "layout")])
        for every, changed in sorted(diffs.items()):
            with self.subTest(every=every), tempfile.TemporaryDirectory() as tmp:
                code, outputs, log = run_filter_step("pull_request", changed, tmp)
                self.assertEqual(code, 0, log)
                for job, script in scripts.items():
                    selected = (outputs[f"{job}-mutations"], outputs[f"{job}-cases"])
                    if job in every:
                        self.assertEqual(selected, ("true", ""), log)
                    elif every:
                        # The other script's files are no case's source or test file.
                        self.assertEqual(selected, ("false", ""), log)
                    else:
                        self.assertEqual(selected[0], "true", log)
                        self.assertLessEqual(set(selected[1].split()), {name for name, *_ in script.CASES}, log)


class DispatchScopeTests(unittest.TestCase):
    """The workflow_dispatch scope input (plan 7.2): without it a dispatch runs every job, like the nightly run."""

    def test_the_input_defaults_to_every_job(self):
        self.assertIn("  workflow_dispatch:\n    inputs:\n", WORKFLOW)
        self.assertIn("        type: choice\n        options: [all, mutations, session]\n        default: all\n", WORKFLOW)
        self.assertIn("          SCOPE: ${{ inputs.scope }}\n", WORKFLOW)

    def test_a_dispatch_without_the_input_runs_every_job(self):
        for scope in ("", "all"):
            with self.subTest(scope=scope), tempfile.TemporaryDirectory() as tmp:
                selected = decisions_with_scope("workflow_dispatch", tmp, scope)
                self.assertEqual(selected, dict.fromkeys(JOBS, True))

    def test_scope_mutations_runs_only_the_two_mutation_jobs_in_full(self):
        with tempfile.TemporaryDirectory() as tmp:
            outputs, _ = filter_outputs("workflow_dispatch", ["docs/ci-simulator.md"], tmp, scope="mutations")
        self.assertEqual({job: outputs[job] == "true" for job in JOBS},
                         {job: job in MUTATION_JOBS for job in JOBS})
        self.assertEqual((outputs["p12-cases"], outputs["p12-shards"], outputs["layout-cases"]), ("", "[1,2,3,4]", ""))

    def test_scope_session_leaves_every_other_job_out(self):
        with tempfile.TemporaryDirectory() as tmp:
            outputs, log = filter_outputs("workflow_dispatch", ["crates/yebisu/src/app.rs"], tmp, scope="session")
        self.assertEqual({job: outputs[job] for job in JOBS}, dict.fromkeys(JOBS, "false"))
        # GitHub reads the matrix of a job that it skips too.
        self.assertEqual((outputs["p12-cases"], outputs["p12-shards"], outputs["layout-cases"]), ("", "[1]", ""))
        self.assertEqual(log.count("not in this dispatch's scope (session)"), len(JOBS))

    def test_only_a_dispatch_reads_the_scope(self):
        for scope in ("mutations", "session"):
            with self.subTest(scope=scope), tempfile.TemporaryDirectory() as tmp:
                self.assertEqual(decisions_with_scope("schedule", tmp, scope), dict.fromkeys(JOBS, True))
            for event in ("push", "pull_request"):
                with self.subTest(scope=scope, event=event):
                    with tempfile.TemporaryDirectory() as one, tempfile.TemporaryDirectory() as two:
                        self.assertEqual(filter_outputs(event, ["docs/ci-simulator.md"], one, scope=scope),
                                         filter_outputs(event, ["docs/ci-simulator.md"], two))

    def test_the_session_job_runs_for_its_scope_only_and_ends_before_its_limit(self):
        job = re.search(r"^  device-session:\n(.*?)^  [a-z][a-z-]*:\n", WORKFLOW, re.S | re.M).group(1)
        # `inputs` is empty for every other event, so no push, pull request or nightly run has this job.
        self.assertTrue(job.startswith("    if: github.event_name == 'workflow_dispatch' && inputs.scope == 'session'\n"
                                       "    runs-on: xcode-27\n    timeout-minutes: 52\n"), job[:200])
        self.assertNotIn("needs:", job)
        self.assertNotRegex(WORKFLOW, r"needs: .*device-session", "no other job waits for it")
        minutes = re.search(r'run: echo "DEVICE_SESSION_DEADLINE=\$\(\( \$\(date \+%s\) \+ (\d+) \* 60 \)\)" >> "\$GITHUB_ENV"', job)
        # Four minutes remain for the upload of the evidence.
        self.assertLessEqual(int(minutes.group(1)), 52 - 4)
        for text in ("        run: just guarded python3 scripts/ios/session-check.py\n", "          name: device-session-evidence\n",
                     "            target/ios-device-session/\n"):
            self.assertEqual(job.count(text), 1, text)
        for text in ("continue-on-error", "secrets.", "contents: write"):
            self.assertNotIn(text, job)


def decisions_with_scope(event, tmp, scope):
    outputs, _ = filter_outputs(event, ["docs/ci-simulator.md"], tmp, scope=scope)
    return {k: v == "true" for k, v in outputs.items() if v in ("true", "false")}


def successful_jobs():
    return [
        {
            "id": index, "name": name, "run_id": RUN, "head_sha": HEAD, "runner_id": 101,
            "status": "completed", "conclusion": "success",
            "steps": [{"name": step, "status": "completed", "conclusion": "success"} for step in (
                "Set up job",
                {"edit-menu": CHECKOUT_STEP}.get(name, name),
                "Complete job",
            )],
        }
        for index, name in enumerate(MACOS_JOBS + MUTATION_JOBS, 1)
    ]


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        code = re.search(r"python3 - <<'PYTHON'\n(.*?)^          PYTHON$", WORKFLOW, re.M | re.S)
        self.assertIsNotNone(code, "the main-tree proof step is missing")
        self.step = {"__name__": "test_ci_job_selection"}
        exec(compile(textwrap.dedent(code.group(1)), ".github/workflows/ci.yml", "exec"), self.step)
        self.jobs = successful_jobs()
        self.pr = {
            "number": 91, "base": {"ref": "main", "repo": {"full_name": REPOSITORY}},
            "head": {"sha": HEAD, "ref": "ci/cargo-cache", "repo": {"full_name": REPOSITORY}},
            "merge_commit_sha": MAIN, "merged_at": "2026-11-20T11:12:07Z",
        }
        self.run = {
            "id": RUN, "run_attempt": 2, "event": "pull_request", "head_sha": HEAD,
            "head_branch": "ci/cargo-cache", "head_repository": {"full_name": REPOSITORY},
            "created_at": "2026-11-20T08:31:05Z", "status": "completed", "pull_requests": [],
            "path": ".github/workflows/ci.yml",
        }
        self.responses = {
            **{f"git/commits/{sha}": {"sha": sha, "tree": {"sha": TREE}} for sha in (MAIN, HEAD, MERGE)},
            f"commits/{MAIN}/pulls?per_page=100": [self.pr],
            RUN_LIST: {"total_count": 1, "workflow_runs": [self.run]},
            JOB_LIST: {"total_count": len(self.jobs), "jobs": self.jobs},
            LOG: f"2026-11-20T10:28:25.3897710Z [command]/opt/homebrew/bin/git log -1 --format=%H\n"
                 f"2026-11-20T10:28:25.3986610Z {MERGE}\n",
        }
        self.requests = []

    def run_gh(self, args, **kwargs):
        command, subcommand, path = args
        self.assertEqual((command, subcommand), ("gh", "api"))
        self.assertTrue(kwargs["capture_output"])
        self.assertTrue(path.startswith(f"repos/{REPOSITORY}/"), path)
        key = path.removeprefix(f"repos/{REPOSITORY}/")
        self.requests.append(key)
        response = self.responses[key]
        if isinstance(response, Exception):
            raise response
        stdout = response if isinstance(response, str) else json.dumps(response)
        return subprocess.CompletedProcess(args, 0, stdout=stdout, stderr="")

    def run_step(self):
        with tempfile.TemporaryDirectory() as tmp:
            output, summary = Path(tmp) / "output", Path(tmp) / "summary"
            output.touch()
            summary.touch()
            env = {"GITHUB_REPOSITORY": REPOSITORY, "GITHUB_SHA": MAIN, "GITHUB_OUTPUT": str(output),
                   "GITHUB_STEP_SUMMARY": str(summary)}
            stdout = io.StringIO()
            with (
                patch.dict(os.environ, env),
                patch.object(subprocess, "run", side_effect=self.run_gh),
                contextlib.redirect_stdout(stdout),
            ):
                self.step["main"]()
            self.logs, self.summary = stdout.getvalue(), summary.read_text()
            value = output.read_text().strip()
        return value.removeprefix("jobs=").split()

    def test_exact_tree_and_complete_latest_attempt_give_per_job_receipts(self):
        self.assertEqual(self.run_step(), list(MACOS_JOBS))
        self.assertIn(TREE, self.summary)
        self.assertNotIn(LOG, self.requests)
        self.assertIn(f"[edit-menu](https://github.com/{REPOSITORY}/actions/runs/{RUN}/job/3)", self.summary)

    def test_one_skipped_step_is_enough_to_run_check_again(self):
        self.jobs[0]["steps"][1]["conclusion"] = "skipped"
        self.jobs[1]["conclusion"] = "failure"
        self.jobs[3]["steps"] = []
        self.jobs[3]["runner_id"] = 0
        self.assertEqual(self.run_step(), ["edit-menu"])

    def test_absent_job_in_latest_attempt_runs_again(self):
        # check no longer runs layout mutations (they have their own job), so its own steps are the evidence.
        del self.jobs[0]["steps"][1]
        self.jobs.pop(1)
        self.responses[JOB_LIST]["total_count"] -= 1
        self.assertEqual(self.run_step(), ["check-ios", "edit-menu", "layout-smoke"])

    def test_checkout_tree_mismatch_runs_edit_menu_again(self):
        self.responses[f"git/commits/{MERGE}"]["tree"]["sha"] = OTHER_TREE
        self.assertEqual(self.run_step(), ["check-ios", "simulator-smoke", "layout-smoke"])

    def test_missing_or_ambiguous_checkout_proof_runs_edit_menu_again(self):
        steps = self.jobs[2]["steps"]
        for checkout_steps in (
            [],
            [{**steps[1], "name": "Verify tested commit bad-sha"}],
            [steps[1], dict(steps[1])],
            [{**steps[1], "conclusion": "failure"}],
        ):
            with self.subTest(checkout_steps=checkout_steps), patch.dict(
                self.jobs[2], {"steps": [steps[0], *checkout_steps, steps[-1]]}
            ):
                self.assertEqual(self.run_step(), ["check-ios", "simulator-smoke", "layout-smoke"])

    def test_gh_denial_puts_the_status_and_message_in_the_log_and_summary(self):
        token = "example-workflow-token"
        error = subprocess.CalledProcessError(
            1, ["gh", "api"], output="response body must stay off the summary",
            stderr=f"gh: Resource not accessible by integration (HTTP 403)\ncredential: {token}\n",
        )
        with patch.dict(os.environ, {"GH_TOKEN": token}), patch.dict(self.responses, {JOB_LIST: error}):
            self.assertEqual(self.run_step(), [])
        for output in (self.logs, self.summary):
            self.assertIn("gh: Resource not accessible by integration (HTTP 403)", output)
            self.assertIn("running every macOS job", output)
            self.assertNotIn(token, output)
            self.assertNotIn("response body must stay off", output)

    def test_missing_conflicting_or_failed_api_evidence_runs_the_full_suite(self):
        cases = (
            (f"git/commits/{HEAD}", {"sha": HEAD, "tree": {"sha": OTHER_TREE}}, "trees differ"),
            (f"commits/{MAIN}/pulls?per_page=100", [self.pr, self.pr], "no unique associated PR"),
            (RUN_LIST, {"total_count": 2, "workflow_runs": [self.run, self.run]}, "no unique CI run"),
            (RUN_LIST, {"total_count": 0, "workflow_runs": []}, "no unique CI run"),
            (RUN_LIST, {"total_count": 1, "workflow_runs": [{**self.run, "status": "in_progress"}]},
             "does not identify a completed run"),
            (RUN_LIST, {"total_count": 1, "workflow_runs": [{**self.run, "path": None}]},
             "does not identify a completed run"),
            (JOB_LIST, {"total_count": len(self.jobs) + 1, "jobs": self.jobs}, "incomplete job listing"),
            (JOB_LIST, subprocess.CalledProcessError(1, ["gh", "api"]), "running every macOS job"),
        )
        for key, response, log in cases:
            with self.subTest(key=key, log=log), patch.dict(self.responses, {key: response}):
                self.assertEqual(self.run_step(), [])
                self.assertIn(log, self.logs)

    def test_duplicate_job_is_ambiguous_even_when_both_pass(self):
        self.jobs.append(copy.deepcopy(self.jobs[0]))
        self.responses[JOB_LIST]["total_count"] += 1
        self.assertEqual(self.run_step(), ["simulator-smoke", "edit-menu", "layout-smoke"])


if __name__ == "__main__":
    unittest.main()
