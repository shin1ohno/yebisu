"""ci.yml's pull request filter for the edit-menu job, and the job's unchanged shape."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
WORKFLOW = (HERE.parents[1] / ".github/workflows/ci.yml").read_text()


class JobTests(unittest.TestCase):
    def job(self):
        match = re.search(r"^  edit-menu:\n(.*?)^  simulator-smoke:\n", WORKFLOW, re.S | re.M)
        self.assertIsNotNone(match)
        return match.group(1)

    def test_one_job_runs_the_four_checks_in_sequence_as_before(self):
        job = self.job()
        self.assertNotIn("matrix", job)
        self.assertIn("run: just guarded python3 scripts/ios/ci-sh1-152.py\n", job)
        self.assertIn("timeout-minutes: 90\n", job)
        self.assertIn("name: edit-menu-evidence\n", job)
        for evidence in ("ios-sh1-152", "ios-sh1-153", "ios-p8-native", "ios-selection-settings", "ios-sh1-156"):
            self.assertIn(f"target/{evidence}/", job)

    def test_no_retry_or_continue_on_error(self):
        job = self.job()
        self.assertNotIn("retry", job.lower())
        self.assertNotIn("continue-on-error", job)

    def test_every_simulator_job_ends_with_the_resend_budget(self):
        """Issue #142 stage 4 (Owner decision 5): more than 3 proven resends fail the job by name,
        judged after every check ran (if: always()), and the ledger is kept as evidence."""
        smoke = re.search(r"^  simulator-smoke:\n(.*?)^  check:\n", WORKFLOW, re.S | re.M).group(1)
        layout = re.search(r"^  layout-smoke:\n(.*?)^  [a-z][a-z-]*:\n", WORKFLOW, re.S | re.M).group(1)
        step = ("      - name: Simulator input resend budget\n        if: always()\n"
                "        run: python3 scripts/ios/resend_budget.py judge target/sim-resends.jsonl\n")
        for name, job, last_check in (("edit-menu", self.job(), "run: just guarded python3 scripts/ios/ci-sh1-152.py\n"),
                                      ("simulator-smoke", smoke, "run: just guarded python3 scripts/ios/p12-ci.py\n"),
                                      ("layout-smoke", layout, "run: just guarded python3 scripts/ios/ci-layout-smoke.py\n")):
            with self.subTest(job=name):
                self.assertEqual(job.count(step), 1)
                self.assertLess(job.index(last_check), job.index(step))
                self.assertLess(job.index(step), job.index("uses: actions/upload-artifact@v4"))
                self.assertIn("            target/sim-resends.jsonl\n", job)

    def test_the_driver_runs_the_four_scripts_in_order(self):
        driver = (HERE / "ci-sh1-152.py").read_text()
        names = re.findall(r'"([a-z0-9_-]+-check\.py)"', driver)
        self.assertEqual(names, ["sh1-152-check.py", "sh1-153-check.py", "p8-native-check.py", "selection-settings-check.py",
                                 "sh1-156-check.py"])
        # L61's secondary-click targets run on the same Simulator, right after SH1-152.
        self.assertIn('["sh1-152-check.py", "sh1_152_targets.py", "sh1-153-check.py"', driver)


def filter_script():
    """The shell body of the changes job's filter step, exactly as the runner executes it."""
    lines = WORKFLOW.splitlines()
    start = next(i for i, line in enumerate(lines) if line == "        run: |" and "set -euo pipefail" in lines[i + 1]) + 1
    body = []
    for line in lines[start:]:
        if line.strip() and not line.startswith(" " * 10):
            break
        body.append(line[10:])
    return "\n".join(body) + "\n"


def git(repo, *args):
    return subprocess.run(["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", *args],
                          check=True, capture_output=True, text=True).stdout.strip()


def decisions(event, changed, tmp, *, skipped_jobs="", invalid_diff=False):
    """Runs the real filter step in a throwaway repository and returns the boolean outputs."""
    return run_filter(event, changed, tmp, skipped_jobs=skipped_jobs, invalid_diff=invalid_diff)[0]


AREA = re.compile(r"^  the diff touches ([a-z-]+)'s area: run it locally; main runs it after the merge$", re.M)
SIMULATOR_JOBS = ("simulator-smoke", "edit-menu", "layout-smoke")


def pr_areas(changed, tmp, *, invalid_diff=False, selectors=None):
    """A pull request's outputs and the Simulator jobs whose area its log says the diff touches."""
    outputs, log = run_filter("pull_request", changed, tmp, invalid_diff=invalid_diff, selectors=selectors)
    return outputs, set(AREA.findall(log))


def run_filter(event, changed, tmp, *, skipped_jobs="", invalid_diff=False, selectors=None):
    """The filter step's boolean outputs and its log."""
    outputs, log = filter_outputs(event, changed, tmp, skipped_jobs=skipped_jobs, invalid_diff=invalid_diff,
                                  selectors=selectors)
    return {k: v == "true" for k, v in outputs.items() if v in ("true", "false")}, log


# The mutation scripts the filter runs to select cases (--select), and the module
# they resolve each case's named test with. They are copied into the throwaway
# checkout after its commits, so the diff stays the test's own; the checkout's
# crate source is then the repository's own (a read-only link), because
# --select reads the module declarations to find each named test's files.
SELECTORS = ("p12-mutations.py", "layout-mutations.py", "named_test_files.py")

# Selector scripts that select no case. The tests that assert only edit-menu's output and the Simulator areas
# give them to the throwaway checkout: the real step still decides those from the diff, while the real scripts'
# two --select calls, about 1.1 s of the 1.55 s of CPU a pull request run takes, would select cases these tests
# never read. Each such test runs the real scripts once on all its paths and asserts the areas there too
# (assert_real_selectors_pass); a test that asserts one script's selection runs that script for real.
NO_CASES = dict.fromkeys(("p12-mutations.py", "layout-mutations.py"),
                         "# Selects no case: prints nothing for --select, --list and --files.\n")


def load_script(name):
    """A script of this checkout's scripts/ios, loaded as a module."""
    import importlib.util
    spec = importlib.util.spec_from_file_location(name.removesuffix(".py").replace("-", "_"), HERE / name)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def assert_real_selectors_pass(case, *paths, areas):
    """Runs the real selector scripts once on PATHS in one pull request diff, which must exit 0 and log the
    Simulator AREAS, the union of the paths' own areas: the step's branches for a non-empty, sharded or full
    selection run before the area lines, and runs with NO_CASES never take them (review M1 of PR #323). A diff
    that mixes a script's FULL_SET_FILES with other paths is refused: the script would select every case before
    it looked at the other paths (review M3), so a test gives those files a diff of their own."""
    for script in NO_CASES:
        full = set(load_script(script).FULL_SET_FILES)
        if set(paths) & full and set(paths) - full:
            raise AssertionError(f"{sorted(set(paths) & full)} make {script} select every case without looking at "
                                 "the other paths: give them a diff of their own")
    with tempfile.TemporaryDirectory() as tmp:
        code, _, log = run_filter_step("pull_request", paths, tmp)
    case.assertEqual(code, 0, log)
    case.assertEqual(set(AREA.findall(log)), areas, f"the Simulator areas of the real selectors' run\n{log}")


def filter_outputs(event, changed, tmp, *, skipped_jobs="", invalid_diff=False, scope="", selectors=None,
                   renamed=None):
    """Every output of the filter step, as strings, and its log. SCOPE is the dispatch input (empty when
    absent); SELECTORS replaces a mutation script's text in the checkout (for the selector guard's tests);
    RENAMED maps a file of the base commit to the name the change moves it to, unchanged (git mv)."""
    code, outputs, log = run_filter_step(event, changed, tmp, skipped_jobs=skipped_jobs, invalid_diff=invalid_diff,
                                         scope=scope, selectors=selectors, renamed=renamed)
    assert code == 0, log
    return outputs, log


# A run of the filter step depends only on its inputs (the arguments below) and on this checkout's workflow and
# scripts, which do not change while a test process runs, so each distinct input runs once per process.
_RUNS = {}


def run_filter_step(event, changed, tmp, *, skipped_jobs="", invalid_diff=False, scope="", selectors=None,
                    renamed=None):
    """The filter step's exit code, outputs and combined stdout and stderr, run in TMP unless a run with the
    same inputs already ran in this process."""
    key = (event, tuple(changed), skipped_jobs, invalid_diff, scope, tuple((selectors or {}).items()),
           tuple((renamed or {}).items()))
    if key not in _RUNS:
        _RUNS[key] = _run_filter_step(event, changed, tmp, skipped_jobs=skipped_jobs, invalid_diff=invalid_diff,
                                      scope=scope, selectors=selectors, renamed=renamed)
    code, outputs, log = _RUNS[key]
    return code, dict(outputs), log


def _run_filter_step(event, changed, tmp, *, skipped_jobs="", invalid_diff=False, scope="", selectors=None,
                     renamed=None):
    """Runs the filter step in a throwaway repository under TMP: its exit code, outputs and combined log."""
    repo = Path(tmp) / "repo"
    repo.mkdir()
    git(repo, "init", "-q", "-b", "main")
    (repo / "README.md").write_text("base\n")
    for path in renamed or {}:
        (repo / path).parent.mkdir(parents=True, exist_ok=True)
        (repo / path).write_text("".join(f"line {number} of a file the change renames\n" for number in range(20)))
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "base")
    base = git(repo, "rev-parse", "HEAD")
    git(repo, "checkout", "-q", "-b", "topic")
    for path in changed:
        (repo / path).parent.mkdir(parents=True, exist_ok=True)
        (repo / path).write_text("changed\n")
    for old, new in (renamed or {}).items():
        (repo / new).parent.mkdir(parents=True, exist_ok=True)
        git(repo, "mv", old, new)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "change")
    head = git(repo, "rev-parse", "HEAD")
    src = repo / "crates/yebisu/src"
    if src.is_dir():
        shutil.rmtree(src)
    src.parent.mkdir(parents=True, exist_ok=True)
    src.symlink_to(HERE.parents[1] / "crates/yebisu/src", target_is_directory=True)
    for selector in SELECTORS:
        (repo / "scripts/ios").mkdir(parents=True, exist_ok=True)
        text = (selectors or {}).get(selector) or (HERE / selector).read_text()
        (repo / "scripts/ios" / selector).write_text(text)
    script = Path(tmp) / "filter.sh"
    script.write_text(filter_script())
    output = Path(tmp) / "output"
    output.write_text("")
    env = {
        **os.environ, "EVENT_NAME": event, "BASE_SHA": "missing" if invalid_diff else base,
        "HEAD_SHA": head, "PUSH_BEFORE": "missing" if invalid_diff else base,
        "RUNNER_TEMP": str(tmp), "GITHUB_OUTPUT": str(output),
        "SKIPPED_JOBS": skipped_jobs, "SCOPE": scope,
    }
    result = subprocess.run(["bash", str(script)], cwd=repo, env=env, capture_output=True, text=True)
    outputs = dict(line.split("=", 1) for line in output.read_text().splitlines())
    return result.returncode, outputs, result.stdout if result.returncode == 0 else result.stdout + result.stderr


def menu_pattern():
    """The menu= pattern exactly as ci.yml defines it."""
    return re.search(r"^          menu='(.*)'$", WORKFLOW, re.M).group(1)


def menu_names_and_dirs():
    """The src/*.rs module names and the src/<dir>/ directories the pattern lists."""
    pattern = menu_pattern()
    names = re.search(r"src/\(\((.*?)\|edit_menu", pattern).group(1).split("|")
    dirs = re.search(r"\|\(([a-z0-9_|]+)\)/\)\)\)$", pattern).group(1).split("|")
    return names, dirs


# Modules main.rs declares that no edit-menu check drives. Evidence per entry: "unreferenced" = no other source file names it
# (git grep); "outside the checks" = referenced only from app.rs/terminal_view.rs paths that none of the four checks' YEBISU_*
# variables switch on (the review of PR 64 judged these by reading the callers); the rest say what the module is.
UNRELATED = {
    "action_view": "unreferenced",
    "app_setup": "unreferenced",
    "background_grace": "outside the checks: the iPad's Background grace, called from reconnect.rs; it grants no grace "
                        "on a Simulator launch with any YEBISU_ variable (launch_restore::qa_launch), so an edit-menu check "
                        "that backgrounds the app sees the links given up as before",
    "core_redial": "outside the checks: Herdr 2 auto-redial, polled from terminal_view.rs; its policy is off on a "
                   "Simulator launch with any YEBISU_ variable (launch_restore::qa_launch), so no edit-menu check reaches it",
    "deep_link": "outside the checks: yebisu:// links (parity #1826), polled from app.rs; it does nothing until the system hands "
                 "one over, which no edit-menu check does",
    "error": "crate error type; a break here fails the compile in the check job",
    "et": "outside the checks: the ET transport of Herdr 2, called from core/transport.rs, liveness.rs, suspend.rs and "
          "the Edit host sheet; it dials ET only for a host saved with an ET destination, which no edit-menu check saves",
    "find": "P13 search; test_find_search_change_skips_it keeps search changes off edit-menu pull requests. Its closing-press "
            "check runs on every terminal KeyDown (terminal_controls.rs) but owns no key unless search was open; push to main runs edit-menu",
    "find_view": "P13 search bar and its open/close focus, which no edit-menu check opens (same decision as find)",
    "forwards": "outside the checks: port forwards (issue 140), polled from app.rs and paused from reconnect.rs; no edit-menu check starts one",
    "front_layer": "outside the checks: P12 front layer, called from app.rs",
    "grace": "the Background grace's state for background_grace.rs, no I/O (same decision as background_grace)",
    "handoff_qa": "YEBISU_HANDOFF_QA is set only by testSH154CoreImage (SmokeQA.swift:532), which none of the four checks runs",
    "history_device": "physical-iPad history capture only; no Simulator edit-menu check drives it",
    "host_env": "outside the checks: a saved host's variables in the Keychain, read by the Herdr 2 worker and the Edit host "
                "sheet; no edit-menu check opens that sheet or saves a variable",
    "host_shell": "outside the checks: the shell chosen for a saved host, read by the Herdr 2 worker and the + menu; no "
                  "edit-menu check opens that menu or chooses a shell",
    "host_settings": "P15 read-only settings file read: the Appearance page (p15_settings_view) and the core dial call it; "
                     "no edit-menu check opens that page or reads a host file",
    "host_text": "outside the checks: what a remote command printed, as one line of an SSH failure text; the edit-menu "
                 "checks run on in-process mock peers, which start no remote command",
    "host_files": "outside the checks: reads files of a host after a tap (parity #958, #91); no edit-menu check taps one",
    "hosts": "outside the checks: host list, called from terminal_view.rs",
    "input_indicator": "#139: tells the SDK the cursor cell moved (invalidate_character_coordinates); decides no "
                       "selection, edit or menu. Its call site is in terminal_view.rs, which the pattern matches",
    "keep_awake": "display idle timer synced by app.rs and reconnect.rs; the edit-menu checks assert selection, "
                  "editing and input behavior without testing display sleep",
    "keys": "outside the checks: device keys, called from settings/key_ops.rs",
    "launch_restore": "outside the checks: cold-launch restore, called from app.rs and terminal_view.rs; a "
                      "Simulator launch with any YEBISU_ variable skips it, so no edit-menu check reaches it",
    "liveness": "outside the checks: the return to links the Background grace held, called from reconnect.rs; no "
                "Simulator launch with a YEBISU_ variable holds links, so no edit-menu check reaches it",
    "mod_view": "#238 E-1 spike: draws a mod scene in M2 only when YEBISU_MOD_FIXTURE is set (shell/mod_dock.rs), "
                "which no edit-menu check sets",
    "motion": "draws what moves over the app (a working agent's ring, a mod's loops); without a slot, as in every edit-menu "
              "check, it only passes the app through",
    "native_menus_qa": "P12 native menu QA scene (YEBISU_P12_QA), called from app.rs",
    "network_path": "outside the checks: the route lookup of the auto-redial (core_redial.rs), whose policy is off on a "
                    "QA launch",
    "notification_settings": "unreferenced",
    "notification_view": "outside the checks: notification banner, called from app.rs",
    "notifications": "delivery and sound; only notifications/preferences.rs is matched",
    "offline_doc_qa": "YEBISU_CORE_OFFLINE_DOC_QA + YEBISU_CORE_QA opt-in fixture; no edit-menu check sets that combination",
    "palette": "the hosted edit-menu checks do not open the palette; its Simulator checks are local gates in docs",
    "p11_observer": "outside the checks: P11 responder observer, called from app.rs and terminal_controls.rs callbacks",
    "p15_settings_view": "unreferenced",
    "reconnect": "outside the checks: reconnect policy, called from terminal_view.rs",
    "remote_sh": "outside the checks: wraps the scripts sent to a host over SSH (same decision as host_text)",
    "settings_spike": "referenced only by settings_pages/INTEGRATION.md",
    "setup": "outside the checks: pairing setup, called from app.rs",
    "split_keyboard_qa": "#277 Simulator QA, called from app.rs: splits the keyboard only with YEBISU_QA_SPLIT_INSET, "
                         "which only testKeyboardSplitInset (SmokeQA+SplitInset.swift) sets; no edit-menu check runs it",
    "suspend": "the Background teardown from reconnect.rs; it also keeps the selected view's last frame "
               "(A2). Called from reconnect.rs and background_grace.rs (same decision as reconnect)",
    "terminal_contrast": "moves a terminal cell's text colour to a readable contrast in the painter; it "
                         "reads and changes nothing that the edit menu uses",
    "terminal_links": "L66 Command + press on a link; it returns at once unless Command is held, which no edit-menu "
                      "check does. Its hook is in terminal_view.rs, which the pattern matches",
    "terminal_tap": "presses a program's button; it sends nothing unless the pane reports the mouse, which no "
                    "edit-menu fixture's pane does",
    "tunnel_end": "ends a tunnel with the SDK teardown receipt: called from core.rs when a link is dropped and from host_settings",
    "upstream": "referenced only by settings_pages/INTEGRATION.md",
    "window_title": "the window's fixed name for the app switcher and the text-entry element's label; decides no selection, edit or menu",
}


class PathFilterTests(unittest.TestCase):
    """Runs the changes job's own filter script, so the pattern and the push-to-main rule are both exercised.

    A pull request never runs edit-menu (owner decision 2026-11-26); there the pattern decides whether the
    log says the diff touches edit-menu's area, which tells the local gate to run the Simulator checks."""

    def edit_menu(self, *paths, event="pull_request"):
        with tempfile.TemporaryDirectory() as tmp:
            if event != "pull_request":
                return decisions(event, paths, tmp)["edit-menu"]
            outputs, areas = pr_areas(paths, tmp, selectors=NO_CASES)
        self.assertFalse(outputs["edit-menu"], "a pull request ran edit-menu")
        return "edit-menu" in areas

    def assert_real_selectors_pass(self, *paths, areas):
        """edit_menu's pull request runs select with NO_CASES, so a test also runs the real selector scripts on
        its paths (module-level assert_real_selectors_pass)."""
        assert_real_selectors_pass(self, *paths, areas=areas)

    def test_edit_menu_rs_change_runs_it(self):
        self.assert_real_selectors_pass("crates/yebisu/src/edit_menu.rs", areas={"edit-menu", "simulator-smoke"})
        self.assertTrue(self.edit_menu("crates/yebisu/src/edit_menu.rs"))

    def test_find_search_change_skips_it(self):
        self.assert_real_selectors_pass("crates/yebisu/src/find/search.rs", "crates/yebisu/src/find.rs",
                                        "crates/yebisu/src/find/ui.rs", "crates/yebisu/src/find/tests.rs",
                                        areas={"simulator-smoke"})
        self.assertFalse(self.edit_menu("crates/yebisu/src/find/search.rs"))
        self.assertFalse(self.edit_menu("crates/yebisu/src/find.rs", "crates/yebisu/src/find/ui.rs", "crates/yebisu/src/find/tests.rs"))

    def test_other_app_code_skips_it(self):
        paths = ("crates/yebisu/src/notifications.rs", "crates/yebisu/src/notifications/sound.rs", "crates/yebisu/src/hosts.rs",
                 "crates/yebisu/src/host_settings/store.rs", "crates/yebisu/src/native_menus_qa.rs", "crates/yebisu/src/p11_observer.rs",
                 "crates/yebisu/src/reconnect.rs", "crates/yebisu/src/upstream/mod.rs", "crates/yebisu/src/setup.rs",
                 "crates/yebisu/locales/en/main.ftl", "crates/yebisu/src/handoff_cjk_tests.rs")
        self.assert_real_selectors_pass(*paths, areas={"simulator-smoke"})
        self.assertFalse(self.edit_menu(*paths))

    def test_keep_awake_only_changes_skip_it(self):
        paths = ("crates/yebisu/src/keep_awake.rs", "crates/yebisu/src/keep_awake/tests.rs")
        self.assert_real_selectors_pass(*paths, areas={"simulator-smoke"})
        for path in paths:
            with self.subTest(path=path):
                self.assertFalse(self.edit_menu(path))

    def test_a_main_push_runs_it_only_for_its_own_files(self):
        """Owner decision 2026-11-27, with its negative control: the same push event selects edit-menu for
        one of its own files and skips it for a file outside them, while nightly and manual runs always run it."""
        self.assertTrue(self.edit_menu("scripts/ios/smoke-qa/Tests/EditMenuQA.swift", event="push"))
        self.assertFalse(self.edit_menu("docs/ci-simulator.md", event="push"))
        self.assertFalse(self.edit_menu("crates/yebisu/src/find/search.rs", event="push"))
        for event in ("schedule", "workflow_dispatch"):
            with self.subTest(event=event):
                self.assertTrue(self.edit_menu("docs/ci-simulator.md", event=event))

    def test_every_own_file_runs_it_on_a_main_push(self):
        for path in ("scripts/ios/smoke-qa/Tests/EditMenuQA.swift", "scripts/ios/smoke-qa/Tests/EditMenuTargetsQA.swift",
                     "scripts/ios/smoke-qa/Tests/SmokeQA+Handoff.swift", "scripts/ios/smoke-qa/Tests/SmokeQA+Input.swift",
                     "scripts/ios/smoke-qa/Tests/SmokeQA+Settings.swift", "scripts/ios/ci-sh1-152.py",
                     "scripts/ios/sh1-152-check.py", "scripts/ios/sh1-153-check.py", "scripts/ios/sh1-156-check.py",
                     "scripts/ios/sh1_152_targets.py", "scripts/ios/sh1_152_oracle.py", "scripts/ios/p8-native-check.py",
                     "scripts/ios/selection-settings-check.py", "crates/yebisu/src/edit_menu.rs",
                     "crates/yebisu/src/edit_menu_qa_sh1_152.rs", "crates/yebisu/src/native_menus.rs",
                     "crates/yebisu/src/native_edit_qa.rs", "crates/yebisu/src/native_observer_qa.rs",
                     "crates/yebisu/src/handoff.rs", "crates/yebisu/src/handoff_view.rs", "crates/yebisu/src/terminal_input.rs"):
            with self.subTest(path=path):
                self.assertTrue(self.edit_menu(path, event="push"))

    def test_a_main_push_of_other_menu_area_files_skips_it(self):
        """Files in the wider pull-request area that are not edit-menu's own: the nightly run covers them."""
        paths = ("Cargo.lock", ".github/workflows/ci.yml", "scripts/ios/lib.sh", "scripts/ios/sim_ready.py",
                 "scripts/ios/smoke-qa/Tests/SmokeQA.swift", "scripts/ios/smoke-qa/Tests/SmokeQA+InputMode.swift",
                 "crates/yebisu/src/terminal_view.rs", "crates/yebisu/src/settings/store.rs")
        self.assert_real_selectors_pass(*paths, areas={"edit-menu", "simulator-smoke"})
        for path in paths:
            with self.subTest(path=path):
                self.assertTrue(self.edit_menu(path), "the pull-request area still names it")
                self.assertFalse(self.edit_menu(path, event="push"))

    def test_a_main_push_with_an_unavailable_diff_runs_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            selected = decisions("push", ["docs/ci-simulator.md"], tmp, invalid_diff=True)
        self.assertTrue(selected["edit-menu"])

    def test_docs_only_and_p12_only_pull_requests_skip(self):
        docs = ("docs/ci-simulator.md", "README.md", "TODO.md")
        p12 = ("scripts/ios/p12-qa/Tests/P12QA.swift", "scripts/ios/p12-qa/project.yml", "scripts/ios/p12-ci.py",
               "scripts/ios/p12-check.py", "scripts/ios/p12-oracle.py", "scripts/ios/test_p12_oracle.py",
               "scripts/ios/p12-mutations.py", "docs/p12-keyless-menus.md")
        other = ("scripts/ios/sim.sh", "scripts/ios/smoke-check.py", "scripts/ios/p9-check.py", "scripts/ios/test_ci_sh1_152.py",
                 "scripts/ios/test_sh1_152_check.py", "scripts/release/check-commit-messages.py", ".github/workflows/testflight.yml",
                 "scripts/ios/fixtures/settings-writer-default.json")
        # p12-mutations.py and p12-oracle.py make the p12 selector run every case, so they get a run of their own
        # and every other path meets its case logic (review M3 of PR #323).
        scripts = ("scripts/ios/p12-mutations.py", "scripts/ios/p12-oracle.py")
        self.assert_real_selectors_pass(*docs, *(path for path in p12 if path not in scripts), *other, areas={"simulator-smoke"})
        self.assert_real_selectors_pass(*scripts, areas={"simulator-smoke"})
        self.assertFalse(self.edit_menu(*docs))
        self.assertFalse(self.edit_menu(*p12))
        self.assertFalse(self.edit_menu(*other))

    def test_every_file_the_checks_exercise_runs_it(self):
        paths = (
            "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "assets/fonts/SauceCodePro/LICENSE.txt",
            "justfile", "scripts/guarded.py", ".github/workflows/ci.yml",
            "scripts/ios/bundle.sh", "scripts/ios/Info.plist", "scripts/ios/lib.sh", "scripts/ios/ci-smoke.py", "scripts/ios/ci-sh1-152.py",
            "scripts/ios/sh1-152-check.py", "scripts/ios/sh1-153-check.py", "scripts/ios/p8-native-check.py", "scripts/ios/selection-settings-check.py",
            "scripts/ios/sh1_152_oracle.py", "scripts/ios/sh1_152_scenes.py", "scripts/ios/sh1_152_transitions.py",
            "scripts/ios/smoke-qa/Tests/EditMenuQA.swift", "scripts/ios/smoke-qa/Tests/SmokeQA.swift", "scripts/ios/smoke-qa/project.yml",
            "crates/yebisu/Cargo.toml", "crates/yebisu/src/main.rs", "crates/yebisu/src/app.rs",
            "crates/yebisu/src/edit_menu.rs", "crates/yebisu/src/edit_menu_gestures.rs", "crates/yebisu/src/edit_menu_qa.rs",
            "crates/yebisu/src/edit_menu_qa_sh1_152.rs", "crates/yebisu/src/edit_menu_tests.rs",
            "crates/yebisu/src/native_menus.rs", "crates/yebisu/src/native_edit_qa.rs", "crates/yebisu/src/native_observer_qa.rs",
            "crates/yebisu/src/terminal_controls.rs", "crates/yebisu/src/terminal_input.rs", "crates/yebisu/src/terminal_view.rs",
            "crates/yebisu/src/input.rs", "crates/yebisu/src/input_geometry.rs",
            "crates/yebisu/src/mock_peer.rs", "crates/yebisu/src/core_mock.rs", "crates/yebisu/src/output_wake.rs", "crates/yebisu/src/core_view.rs", "crates/yebisu/src/core_paste_view.rs",
            "crates/yebisu/src/observation.rs", "crates/yebisu/src/observation/tests.rs",
            # Issue #142 stage 2: its subscriber feeds the input receipts every check reads through qa.state.
            "crates/yebisu/src/diagnostics.rs",
            "crates/yebisu/src/handoff.rs", "crates/yebisu/src/handoff_view.rs",
            "crates/yebisu/src/settings.rs", "crates/yebisu/src/settings_view.rs", "crates/yebisu/src/settings/store.rs",
            "crates/yebisu/src/settings_sheet.rs", "crates/yebisu/src/settings_sheet/view.rs",
        )
        self.assert_real_selectors_pass(*paths, areas={"edit-menu", "simulator-smoke"})
        for path in paths:
            with self.subTest(path=path):
                self.assertTrue(self.edit_menu(path))

    def test_the_stage_4_harness_scripts_are_in_both_simulator_areas(self):
        paths = ("scripts/ios/sim_ready.py", "scripts/ios/resend_budget.py")
        self.assert_real_selectors_pass(*paths, areas={"edit-menu", "simulator-smoke"})
        for path in paths:
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                selected, areas = pr_areas([path], tmp, selectors=NO_CASES)
                self.assertEqual(areas, {"edit-menu", "simulator-smoke"})
                self.assertFalse(selected["edit-menu"])
                self.assertFalse(selected["simulator-smoke"])

    def test_every_path_added_after_review_runs_it(self):
        """Each path the first review found the checks driving but the pattern missing."""
        paths = (
            "crates/yebisu/fixtures/endpoint-snapshot-v1.json", "crates/yebisu/fixtures/endpoint-welcome-v1.json",
            "crates/yebisu/src/handoff_clipboard.rs", "crates/yebisu/src/handoff_ticket.rs",
            "crates/yebisu/src/core.rs", "crates/yebisu/src/core/paste.rs", "crates/yebisu/src/core/paste_path.rs", "crates/yebisu/src/core/worker.rs",
            "crates/yebisu/src/core/screen.rs", "crates/yebisu/src/core/store.rs", "crates/yebisu/src/core/publication_probe/peer.rs",
            "crates/yebisu/src/core_mock/paste.rs", "crates/yebisu/src/core_mock/transport.rs",
            "crates/yebisu/src/live.rs", "crates/yebisu/src/live/tests.rs",
            "crates/yebisu/src/notifications/preferences.rs", "crates/yebisu/src/theme_picker/mod.rs", "crates/yebisu/src/theme_picker/tests.rs",
            "crates/yebisu/src/animation_qa.rs", "crates/yebisu/src/animation_qa/tests.rs",
            "crates/yebisu/src/actions.rs", "crates/yebisu/src/settings_pages/fonts.rs", "crates/yebisu/src/settings_pages/keyboard.rs",
            "crates/yebisu/src/mock_commands.rs", "crates/yebisu/src/mock_notifications.rs",
            "crates/yebisu/src/link.rs", "crates/yebisu/src/theme.rs", "crates/yebisu/src/board.rs", "crates/yebisu/src/i18n.rs",
            "scripts/ios/sh1-156-check.py", "crates/yebisu/src/sh1_156_qa.rs",
            "crates/yebisu/src/input_retirement.rs", "crates/yebisu/src/native_retirement.rs",
            "scripts/ios/search-check.py", "scripts/ios/test_search_check.py",
        )
        self.assert_real_selectors_pass(*paths, areas={"edit-menu", "simulator-smoke"})
        for path in paths:
            with self.subTest(path=path):
                self.assertTrue(self.edit_menu(path))

    def test_the_qa_layer_runs_it(self):
        """UI test redesign S4: all five checks launch with YEBISU_QA_AX, press QA identifiers and wait on qa.state."""
        names = ("qa_ax", "qa_ax_core", "qa_ax_ids", "qa_ax_input", "qa_ax_keys", "qa_ax_layer", "qa_ax_native", "qa_ax_peer", "qa_ax_root")
        self.assert_real_selectors_pass(*(f"crates/yebisu/src/{name}.rs" for name in names), areas={"edit-menu", "simulator-smoke"})
        for name in names:
            with self.subTest(module=name):
                self.assertTrue(self.edit_menu(f"crates/yebisu/src/{name}.rs"))

    def test_a_sibling_of_an_added_path_that_no_check_drives_still_skips(self):
        """The additions are exact: notifications/ is not taken whole, only preferences.rs."""
        self.assert_real_selectors_pass("crates/yebisu/src/notifications/sound.rs", "crates/yebisu/src/notifications/tests.rs",
                                        "crates/yebisu/fixtures-other/x.json", areas={"simulator-smoke"})
        self.assertFalse(self.edit_menu("crates/yebisu/src/notifications/sound.rs"))
        self.assertFalse(self.edit_menu("crates/yebisu/src/notifications/tests.rs"))
        self.assertFalse(self.edit_menu("crates/yebisu/fixtures-other/x.json"))

    def test_every_listed_app_file_exists(self):
        """A renamed or removed file would silently stop selecting the jobs."""
        root = HERE.parents[1]
        names, dirs = menu_names_and_dirs()
        self.assertIn("settings_view", names)
        self.assertIn("handoff_clipboard", names)
        # The menu's Paste asks for a copied file first.
        self.assertIn("clipboard_file", names)
        self.assertIn("core", dirs)
        for name in names:
            with self.subTest(name=name):
                self.assertTrue((root / "crates/yebisu/src" / f"{name}.rs").is_file())
        for name in dirs:
            with self.subTest(directory=name):
                self.assertTrue((root / "crates/yebisu/src" / name).is_dir())
        self.assertTrue((root / "crates/yebisu/src/notifications/preferences.rs").is_file())
        self.assertTrue((root / "crates/yebisu/fixtures").is_dir())

    def test_every_module_in_main_is_matched_or_reviewed_as_unrelated(self):
        """The pattern is a list, so a module added later is silently left out. Fail until someone decides."""
        pattern = re.compile(menu_pattern())
        declared = set(re.findall(r"^mod ([a-z0-9_]+);", (HERE.parents[1] / "crates/yebisu/src/main.rs").read_text(), re.M))
        unclassified = []
        for name in sorted(declared):
            matched = any(pattern.search(f"crates/yebisu/src/{rel}") for rel in (f"{name}.rs", f"{name}/mod.rs"))
            if not matched and name not in UNRELATED and not name.endswith("_tests"):
                unclassified.append(name)
        self.assertEqual(unclassified, [], "main.rs declares modules neither matched by menu= in ci.yml nor listed in UNRELATED: add them to the "
                         "pattern if an edit-menu check drives them, else to UNRELATED with the reason")
        for name, reason in UNRELATED.items():
            with self.subTest(unrelated=name):
                self.assertIn(name, declared, f"{name} is no longer declared in main.rs; drop it from UNRELATED")
                self.assertFalse(any(pattern.search(f"crates/yebisu/src/{rel}") for rel in (f"{name}.rs", f"{name}/mod.rs")),
                                 f"{name} is now matched by the pattern; drop it from UNRELATED ({reason})")

    def test_unrelated_jobs_keep_their_own_filters(self):
        with tempfile.TemporaryDirectory() as tmp:
            selected, areas = pr_areas(["crates/yebisu/src/find/search.rs"], tmp)
        self.assertEqual(selected, {"check-ios": True, "check-linux": True, "check-mac-tests": False,
                                    "p12-mutations": False, "simulator-smoke": False, "edit-menu": False,
                                    "layout-smoke": False, "layout-mutations": False})
        self.assertEqual(areas, {"simulator-smoke"})


class PullRequestSimulatorTests(unittest.TestCase):
    """Owner decision 2026-11-26: PRs merge on local tests, so no Simulator job runs on a pull request,
    while main pushes, the nightly run and manual dispatches select them exactly as before."""

    # Paths that selected each Simulator job on a pull request before the decision, and the workflow itself.
    PATHS = (".github/workflows/ci.yml", "Cargo.lock", "justfile", "crates/yebisu/src/edit_menu.rs",
             "crates/yebisu/src/find/search.rs", "scripts/ios/smoke-qa/Tests/SmokeQA.swift", "scripts/ios/p12-qa/project.yml",
             "scripts/ios/sim_ready.py", "crates/yebisu/src/layout.rs", "docs/ci-simulator.md")

    def test_no_pull_request_runs_a_simulator_job(self):
        for path in self.PATHS:
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                selected = decisions("pull_request", [path], tmp)
                self.assertEqual({job: selected[job] for job in SIMULATOR_JOBS}, dict.fromkeys(SIMULATOR_JOBS, False))
        with tempfile.TemporaryDirectory() as tmp:
            selected = decisions("pull_request", list(self.PATHS), tmp)
        self.assertEqual({job: selected[job] for job in SIMULATOR_JOBS}, dict.fromkeys(SIMULATOR_JOBS, False))
        self.assertTrue(selected["check-ios"])
        self.assertTrue(selected["layout-mutations"])

    def test_an_unavailable_diff_runs_check_but_no_simulator_job(self):
        with tempfile.TemporaryDirectory() as tmp:
            selected, areas = pr_areas(["docs/ci-simulator.md"], tmp, invalid_diff=True)
        self.assertEqual(selected, {"check-ios": True, "check-linux": True, "check-mac-tests": False,
                                    "p12-mutations": True, "simulator-smoke": False, "edit-menu": False,
                                    "layout-smoke": False, "layout-mutations": True})
        self.assertEqual(areas, set())

    def test_main_push_schedule_and_manual_runs_select_every_simulator_job(self):
        """Every Simulator job, except that a main push selects edit-menu only for its own files (owner decision
        2026-11-27, PathFilterTests). A main push runs no mutation job (owner decision 2026-12-04)."""
        for event in ("push", "schedule", "workflow_dispatch"):
            with self.subTest(event=event), tempfile.TemporaryDirectory() as tmp:
                selected, log = run_filter(event, ["docs/ci-simulator.md"], tmp)
            self.assertEqual(selected, {"check-ios": True, "check-linux": True, "check-mac-tests": True,
                                        "p12-mutations": event != "push", "simulator-smoke": True,
                                        "edit-menu": event != "push",
                                        "layout-smoke": True, "layout-mutations": event != "push"})
            self.assertNotIn("area", log)

    def test_the_jobs_themselves_refuse_a_pull_request(self):
        for job in ("edit-menu", "simulator-smoke"):
            with self.subTest(job=job):
                self.assertIn(f"  {job}:\n    needs: changes\n"
                              f"    if: github.event_name != 'pull_request' && needs.changes.outputs.{job} == 'true'\n", WORKFLOW)
        self.assertIn("    if: github.event_name != 'pull_request' && github.ref == 'refs/heads/main' "
                      "&& needs.changes.outputs.layout-smoke == 'true'\n", WORKFLOW)


if __name__ == "__main__":
    unittest.main()
