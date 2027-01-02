"""session-check.py: how the session is built and run, what is kept of it, and when the run is good."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

from test_session_oracle import COMMIT, good

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
spec = importlib.util.spec_from_file_location("session_check", HERE / "session-check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def quiet(function, *arguments, **options):
    """The result and what was printed."""
    said = io.StringIO()
    with contextlib.redirect_stdout(said):
        return function(*arguments, **options), said.getvalue()


class Directory(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)


class CommandTests(Directory):
    def recorded(self, function, *arguments, answers=()):
        """The commands `function` runs, with the output that each (command, text) of ANSWERS gives."""
        calls = []

        def run(command, **options):
            calls.append((list(command), options))
            text = next((text for start, text in answers if list(command)[:len(start)] == list(start)), "")
            return subprocess.CompletedProcess(command, 0, stdout=text, stderr="")
        with mock.patch.object(check.subprocess, "run", side_effect=run):
            result, _ = quiet(function, *arguments)
        return result, calls

    def test_the_app_is_built_as_for_the_ipad_and_knows_its_commit(self):
        app, [(command, options)] = self.recorded(check.build, COMMIT, lambda: 60, answers=[(["bash"], "note\n/x/yebisu.app\n")])
        self.assertEqual(app, "/x/yebisu.app")
        self.assertEqual(command[:2], ["bash", "scripts/ios/bundle.sh"])
        self.assertEqual(options["env"]["YEBISU_COMMIT"], COMMIT)
        self.assertEqual(options["timeout"], 60)
        # device.sh --session builds with these for the iPad.
        device = (HERE / "device.sh").read_text()
        self.assertIn("session_args=(--features device-check)", device)
        self.assertEqual(command[command.index("--no-default-features"):], ["--no-default-features", "--features", "device-check"])
        self.assertNotIn("--target", command, "bundle.sh builds for the Simulator unless it is told another target")

    def test_a_tree_with_changes_says_so(self):
        answers = [(["git", "rev-parse"], COMMIT + "\n")]
        self.assertEqual(self.recorded(check.commit, answers=answers)[0], COMMIT)
        answers.append((["git", "status"], " M x\n"))
        self.assertEqual(self.recorded(check.commit, answers=answers)[0], COMMIT + "-dirty")

    def test_only_the_session_test_runs(self):
        command = check.test_command(Path("/p"), "UDID", Path("/r.xcresult"))
        self.assertEqual(command[:2], ["xcodebuild", "test"])
        self.assertEqual([word for word in command if word.startswith("-only-testing")],
                         ["-only-testing:SmokeOracle/SmokeQA/testDeviceSession"])
        self.assertIn("id=UDID", command)
        source = (HERE / "smoke-qa/Tests/SmokeQA+DeviceSession.swift").read_text(encoding="utf-8")
        self.assertIn("extension SmokeQA {", source)
        self.assertIn("func testDeviceSession() throws {", source)

    def test_the_simulator_gets_the_input_sources_before_the_app(self):
        answers = [(["xcrun", "simctl", "get_app_container"], "/container\n")]
        container, calls = self.recorded(check.install, "UDID", "/x/yebisu.app", answers=answers)
        self.assertEqual(container, Path("/container"))
        words = [" ".join(command) for command, _ in calls]
        self.assertIn("ios_sim_boot", words[0])
        sources = next(at for at, line in enumerate(words) if "AppleKeyboards -array en_US" in line and "ja_JP-Romaji" in line)
        stopped = next(at for at, line in enumerate(words) if "simctl shutdown UDID" in line)
        again = next(at for at, line in enumerate(words) if at > stopped and "ios_sim_boot" in line)
        installed = next(at for at, line in enumerate(words) if "simctl install UDID /x/yebisu.app" in line)
        self.assertEqual(sorted((sources, stopped, again, installed)), [sources, stopped, again, installed])


class TestRunTests(Directory):
    """The XCUITest is stopped in time, and a run that never came to a test is sent once more."""

    def run_test(self, results, left):
        seen = []

        def run_test(command, cwd, limit):
            seen.append((limit, os.environ["TEST_RUNNER_DEVICE_SESSION_SECONDS"]))
            return results[len(seen) - 1]
        # sim_ready.run_test waits for the listing again through its default argument.
        with (mock.patch.object(check, "run"), mock.patch.object(check.sim_ready, "wait_for_destination"),
              mock.patch.object(check.sim_ready.run_test, "__defaults__", (lambda *_: None,)),
              mock.patch.object(check.input_mode, "run_test", side_effect=run_test), mock.patch.dict(os.environ),
              mock.patch.object(check.resend_budget, "record") as budget):
            done, said = quiet(check.test, "UDID", self.root, lambda: left)
        return done, said, seen, budget

    def test_the_time_after_the_test_is_kept_back(self):
        done, _, seen, budget = self.run_test([(0, "DEVICE_SESSION_STEP {}\n", "", None)], 1000)
        self.assertEqual(seen, [(1000 - check.AFTER, str(1000 - check.AFTER - 180))])
        self.assertEqual(done.returncode, 0)
        self.assertEqual((self.root / "xctest.stdout").read_text(), "DEVICE_SESSION_STEP {}\n")
        budget.assert_called_once_with("session-check", "DEVICE_SESSION_STEP {}\n")

    def test_a_test_without_time_left_still_gets_a_minute_and_its_end_is_said(self):
        _, said, seen, _ = self.run_test([(-15, "", "", {"reason": "timeout", "step": None, "after_s": 60.1})], 10)
        self.assertEqual(seen, [(60, "30")])
        self.assertIn("no time left", said)

    def test_a_run_that_found_no_device_is_sent_once_more(self):
        missing = check.sim_ready.MISSING
        done, _, seen, budget = self.run_test([(70, missing, "", None), (0, "Test Case 'x' started\n", "", None)], 1000)
        self.assertEqual((len(seen), done.returncode), (2, 0))
        self.assertIn("destination-retry", budget.call_args.args[1])


class EvidenceTests(Directory):
    def container(self):
        session = self.root / "data/Documents/device-check/20270101T000000Z"
        (session / "owner").mkdir(parents=True)
        (session / "owner/yebisu-settings.json").write_text("{}")
        run = good()
        (session / "events.jsonl").write_text("".join(json.dumps(event) + "\n" for event in run.events))
        results = {**run.results, "session": session.name, "catalog": "first-ten-minutes", "items": [{"item": "dc-p4/2.3", "status": "pass"}]}
        (session / "results.json").write_text(json.dumps(results))
        logs = self.root / "data/Library/Application Support/yebisu/logs"
        logs.mkdir(parents=True)
        for name in ("yebisu.jsonl", "yebisu.jsonl.1"):
            (logs / name).write_text(name)
        (self.root / "data/Documents/app-stderr.log").write_text("said")
        return self.root / "data"

    def test_a_session_is_copied_without_the_owners_settings_and_ingest_refuses_it(self):
        out = self.root / "out"
        out.mkdir()
        before = subprocess.run(["git", "status", "--porcelain", "device-check"], cwd=ROOT, capture_output=True, text=True).stdout
        found, said = quiet(check.evidence, self.container(), out, good().steps, COMMIT)
        self.assertEqual(found.sessions, 1)
        self.assertEqual(len(found.events), len(good().events))
        self.assertTrue((out / "session/20270101T000000Z/events.jsonl").is_file())
        self.assertFalse((out / "session/20270101T000000Z/owner").exists())
        # The real script, on results that name the Simulator.
        self.assertEqual((found.ingest[0], found.ingest[2]), (1, False))
        self.assertIn("results from simulator prove nothing about a device", found.ingest[1])
        self.assertIn("simulator, commit " + COMMIT[:12], said)
        after = subprocess.run(["git", "status", "--porcelain", "device-check"], cwd=ROOT, capture_output=True, text=True).stdout
        self.assertEqual(before, after)

    def test_an_app_that_wrote_no_session_is_judged_as_such(self):
        out = self.root / "out"
        out.mkdir()
        (self.root / "data/Documents").mkdir(parents=True)
        found, _ = quiet(check.evidence, self.root / "data", out, [], COMMIT)
        self.assertEqual((found.sessions, found.events, found.results, found.ingest[0]), (0, [], {}, None))

    def test_the_logs_are_kept(self):
        out = self.root / "out"
        out.mkdir()
        with mock.patch.object(check.crash_reports, "copy_since", return_value=["yebisu-1.ips"]) as crashes:
            _, said = quiet(check.logs, self.container(), out, 12.0)
        crashes.assert_called_once_with(12.0, out / "crash-reports")
        self.assertIn("yebisu-1.ips", said)
        self.assertEqual(sorted(path.name for path in (out / "log").iterdir()), ["app-stderr.log", "yebisu.jsonl", "yebisu.jsonl.1"])

    def test_pictures_get_the_names_of_their_steps(self):
        def export(command, **_):
            to = Path(command[command.index("--output-path") + 1])
            to.mkdir()
            items = []
            for at, (name, text) in enumerate([("session-001-start_0_A.png", "p1"), ("session-002-keys-text-typed_0_B.png", "p2"),
                                               ("session-steps_0_C.json", '[{"step": "start"}]'), ("state-wait-failed_0_D.png", "p3")]):
                (to / f"{at}{Path(name).suffix}").write_text(text)
                items.append({"exportedFileName": f"{at}{Path(name).suffix}", "suggestedHumanReadableName": name})
            (to / "manifest.json").write_text(json.dumps([{"attachments": items}]))
            return subprocess.CompletedProcess(command, 0)
        with mock.patch.object(check.subprocess, "run", side_effect=export):
            steps = check.pictures(self.root)
        self.assertEqual(steps, [{"step": "start"}])
        self.assertEqual(sorted(path.name for path in (self.root / "steps").iterdir()),
                         ["001-start.png", "002-keys-text-typed.png", "steps.json"])

    def test_without_attachments_the_lines_of_the_output_have_to_do(self):
        with mock.patch.object(check.subprocess, "run", return_value=subprocess.CompletedProcess([], 1)):
            self.assertIsNone(check.pictures(self.root))


class ReportTests(Directory):
    def report(self, run, tested=0):
        return quiet(check.report, run, tested, self.root)

    def test_a_good_run_ends_with_0_and_says_what_it_does_not_prove(self):
        code, said = self.report(good())
        self.assertEqual(code, 0, said)
        self.assertIn(f"SESSION VERDICT: {len(check.session_oracle.QUESTIONS)} of {len(check.session_oracle.QUESTIONS)} questions PASS", said)
        self.assertIn("SESSION SCOPE: Simulator results prove nothing about a real input method or a real hardware keyboard.", said)
        self.assertEqual(said.count("\nSESSION PASS: "), len(check.session_oracle.QUESTIONS) + 1)
        kept = json.loads((self.root / "verdict.json").read_text())
        self.assertEqual((kept["passed"], kept["scope"]), (True, check.session_oracle.SCOPE))
        self.assertIn((self.root / "verdict.txt").read_text(), said)

    def test_one_question_without_a_pass_or_a_failed_test_ends_with_1(self):
        wrong = good()
        wrong.results["finished"] = False
        for run, tested, word in ((wrong, 0, "SESSION FAIL: the session goes on to its end"),
                                  (good(), 65, "SESSION FAIL: the XCUITest ended by itself without a failure (exit 65)"),
                                  (check.session_oracle.Run(), 0, "SESSION NOT SHOWN: the app reaches the start page")):
            with self.subTest(word=word):
                code, said = self.report(run, tested)
                self.assertEqual(code, 1)
                self.assertIn(word, said)
                self.assertIn("does not work yet", said)


class MainTests(Directory):
    """The order of the run, and that the Simulator goes away whatever happened."""

    def main(self, **parts):
        calls = []
        names = {"commit": COMMIT, "build": "/x/yebisu.app", "simulator": "UDID", "install": self.root / "data",
                 "test": subprocess.CompletedProcess([], 0, "", ""), "stop": None, "logs": None, "pictures": [], "evidence": good(), "report": 0}

        def part(name):
            def call(*_, **__):
                calls.append(name)
                result = parts.get(name, names[name])
                if isinstance(result, Exception):
                    raise result
                return result
            return call

        def run(command, **_):
            calls.append(" ".join(command[:3]))
            return subprocess.CompletedProcess(command, 0)
        with contextlib.ExitStack() as stack:
            for name in names:
                stack.enter_context(mock.patch.object(check, name, side_effect=part(name)))
            stack.enter_context(mock.patch.object(check.subprocess, "run", side_effect=run))
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            try:
                code = check.main(["--out", str(self.root / "out")])
            except RuntimeError as error:
                code = error
        return code, calls

    def test_the_app_is_stopped_before_its_files_are_read(self):
        code, calls = self.main()
        self.assertEqual(code, 0)
        self.assertEqual(calls, ["commit", "build", "simulator", "install", "test", "stop", "logs", "pictures", "evidence",
                                 "xcrun simctl shutdown", "xcrun simctl delete", "report"])

    def test_a_failed_step_keeps_the_logs_and_deletes_the_simulator(self):
        code, calls = self.main(test=RuntimeError("no xcodegen"))
        self.assertEqual(str(code), "no xcodegen")
        self.assertEqual(calls[-4:], ["stop", "logs", "xcrun simctl shutdown", "xcrun simctl delete"])

    def test_the_deadline_comes_from_the_job(self):
        seen = {}

        def build(_, left):
            seen["left"] = left()
            raise RuntimeError("enough")
        for given, low, high in ((str(check.time.time() + 500), 490, 501), ("", 1790, 1801)):
            with self.subTest(given=given), mock.patch.dict(os.environ, {check.DEADLINE: given}):
                with mock.patch.object(check, "commit", return_value=COMMIT), mock.patch.object(check, "build", side_effect=build):
                    with self.assertRaises(RuntimeError), tempfile.TemporaryDirectory() as out:
                        check.main(["--out", str(Path(out) / "out")])
                self.assertTrue(low < seen["left"] < high, seen)


if __name__ == "__main__":
    unittest.main()
