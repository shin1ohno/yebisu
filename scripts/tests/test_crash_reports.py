"""Issues #261 and #301: a Simulator job keeps the crash reports its run wrote, and after a failure the
Simulator's own log: an app that never started leaves no report."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

REPO = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("crash_reports", REPO / "scripts/ios/crash_reports.py")
crash_reports = importlib.util.module_from_spec(spec)
spec.loader.exec_module(crash_reports)


class CopySince(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.source = self.root / "DiagnosticReports"
        self.source.mkdir()
        self.destination = self.root / "evidence" / "crash-reports"

    def report(self, name, age):
        path = self.source / name
        path.write_text('{"app_name":"SpringBoard","platform":7}\n{}\n')
        stamp = time.time() - age
        os.utime(path, (stamp, stamp))
        return path

    def test_only_reports_written_since_the_start_are_copied(self):
        self.report("SpringBoard-2026-11-27-090225.ips", age=10)
        self.report("yebisu-2026-11-27-090300.ips", age=5)
        self.report("SpringBoard-2026-11-20-120000.ips", age=3600)  # an older run's report
        (self.source / "notes.txt").write_text("not a report")
        copied = crash_reports.copy_since(time.time() - 60, self.destination, self.source)
        self.assertEqual(copied, ["SpringBoard-2026-11-27-090225.ips", "yebisu-2026-11-27-090300.ips"])
        self.assertEqual(sorted(p.name for p in self.destination.iterdir()), copied)
        self.assertIn('"platform":7', (self.destination / copied[0]).read_text())

    def test_no_new_report_creates_nothing(self):
        # Negative control: an old report alone neither copies nor creates the directory.
        self.report("SpringBoard-2026-11-20-120000.ips", age=3600)
        self.assertEqual(crash_reports.copy_since(time.time() - 60, self.destination, self.source), [])
        self.assertFalse(self.destination.exists())

    def test_a_missing_reports_directory_copies_nothing(self):
        missing = self.root / "absent"
        self.assertEqual(crash_reports.copy_since(0, self.destination, missing), [])

    def test_an_unreadable_report_is_named_and_the_rest_are_copied(self):
        locked = self.report("SpringBoard-a.ips", age=1)
        self.report("SpringBoard-b.ips", age=1)
        locked.chmod(0)
        self.addCleanup(locked.chmod, 0o644)
        copied = crash_reports.copy_since(time.time() - 60, self.destination, self.source)
        self.assertEqual(len(copied), 2)
        self.assertTrue(copied[0].startswith("SpringBoard-a.ips (skipped: "), copied)
        self.assertEqual(copied[1], "SpringBoard-b.ips")


class Keep(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.source = Path(temporary.name) / "DiagnosticReports"
        self.source.mkdir()
        self.kept = Path(temporary.name) / "crash-reports"

    def keep(self, failed, run):
        log = io.StringIO()
        with patch.object(crash_reports.subprocess, "run", side_effect=run) as ran, contextlib.redirect_stdout(log):
            crash_reports.keep("CI SMOKE", "udid", time.time() - 60, self.kept, failed=failed, source=self.source)
        return ran, log.getvalue()

    def test_a_crash_of_the_app_is_named_in_the_job_log(self):
        body = {"exception": {"type": "EXC_CRASH", "signal": "SIGABRT"}, "faultingThread": 0, "usedImages": [{"name": "yebisu"}],
                "threads": [{"name": "main", "triggered": True, "frames": [{"imageIndex": 0, "symbol": "startup_probe"}]}]}
        (self.source / "yebisu-2027-01-01.ips").write_text("{}\n" + json.dumps(body))
        ran, log = self.keep(False, None)
        self.assertIn("CI SMOKE crash reports 1 yebisu-2027-01-01.ips", log)
        self.assertIn("EXC_CRASH SIGABRT", log)
        self.assertIn("yebisu startup_probe", log)
        ran.assert_not_called()  # a passing run keeps no log

    def test_a_failed_run_keeps_what_the_simulator_logged_of_the_app(self):
        def run(command, **kwargs):
            self.assertEqual(command[:6], ["xcrun", "simctl", "spawn", "udid", "log", "show"])
            self.assertIn("com.shin1ohno.yebisu", command[-1])
            self.assertIsNotNone(kwargs["timeout"])
            kwargs["stdout"].write(b"runningboardd: launch refused\n")
            return subprocess.CompletedProcess(command, 0)

        _, log = self.keep(True, run)
        self.assertIn("CI SMOKE crash reports 0", log)
        self.assertIn("simulator.log 30 bytes, exit 0", log)
        self.assertEqual((self.kept / "simulator.log").read_text(), "runningboardd: launch refused\n")

    def test_a_log_that_cannot_be_kept_does_not_hide_the_failure(self):
        for error in (subprocess.TimeoutExpired("log", 120), FileNotFoundError("xcrun")):
            _, log = self.keep(True, error)
            self.assertIn(f"no simulator log: {type(error).__name__}", log)


class SuiteWiring(unittest.TestCase):
    def test_the_simulator_smoke_runs_keep_theirs_before_deleting_the_simulator(self):
        workflow = (REPO / ".github/workflows/ci.yml").read_text()
        for script, call, directory, artifact in (
            ("ci-smoke.py", "crash_reports.keep('CI SMOKE'", "target/ios-smoke/*/", "simulator-smoke-evidence"),
            ("p12-ci.py", 'smoke.crash_reports.keep("P12 CI"', "target/p12-evidence/", "p12-native-menu-evidence"),
        ):
            with self.subTest(script=script):
                source = (REPO / "scripts/ios" / script).read_text()
                finally_block = source.split("    finally:\n", 1)[1]
                self.assertLess(finally_block.index(call), finally_block.index("'delete'" if "'delete'" in finally_block else '"delete"'))
                self.assertIn(directory, workflow.split(f"name: {artifact}", 1)[1][:400])

    def test_the_edit_menu_suite_copies_reports_before_deleting_its_simulator(self):
        source = (REPO / "scripts/ios/ci-sh1-152.py").read_text()
        finally_block = source.split("    finally:\n", 1)[1]
        self.assertLess(finally_block.index("crash_reports.copy_since(started, EVIDENCE)"),
                        finally_block.index('"simctl", "delete"'))
        self.assertIn('"target" / "ios-sh1-152" / "crash-reports"', source)
        # The uploaded edit-menu evidence includes that directory.
        workflow = (REPO / ".github/workflows/ci.yml").read_text()
        evidence = workflow.split("name: edit-menu-evidence", 1)[1].split("\n  simulator-smoke:", 1)[0]
        self.assertIn("target/ios-sh1-152/", evidence)

    def test_the_suite_module_loads(self):
        result = subprocess.run([sys.executable, "-I", "-c",
                                 "import importlib.util,sys;p=sys.argv[1];s=importlib.util.spec_from_file_location('m',p);"
                                 "m=importlib.util.module_from_spec(s);s.loader.exec_module(m);print(m.EVIDENCE)",
                                 str(REPO / "scripts/ios/ci-sh1-152.py")], capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(result.stdout.strip().endswith("target/ios-sh1-152/crash-reports"), result.stdout)


if __name__ == "__main__":
    unittest.main()
