"""Review 946992656: the smoke run also launches the app on the oldest iPadOS it supports."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('ci_smoke_oldest', HERE / 'ci-smoke.py')
ci_smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_smoke)

PREFIX = 'com.apple.CoreSimulator.SimRuntime.iOS-'
IPAD = {'name': 'iPad Pro 13-inch (M5)', 'isAvailable': True, 'deviceTypeIdentifier': 'ipad-pro-13'}


def installed(*versions):
    return {PREFIX + version: [IPAD] for version in versions}


class OldestRuntimeTests(unittest.TestCase):
    def run_oldest(self, devices):
        """main(oldest=True) with a fake simctl: the commands it ran and its log."""
        calls = []

        def check_output(command, **_):
            calls.append(command)
            return json.dumps({'devices': devices}) if command[2] == 'list' else 'oldest-udid\n'

        def run(command, **kwargs):
            calls.append(command)
            if command[0] != 'xcrun':
                self.assertEqual(kwargs['env']['HERDR_IOS_SIMULATOR'], 'oldest-udid')
                self.assertTrue(kwargs['check'])
            return subprocess.CompletedProcess(command, 0)

        log = io.StringIO()
        def run_limited(command, env):
            run(command, env=env, check=True)

        with patch.object(ci_smoke.crash_reports, 'keep'), \
                patch.object(ci_smoke, 'run_limited', side_effect=run_limited), \
                patch.object(ci_smoke.subprocess, 'check_output', side_effect=check_output), \
                patch.object(ci_smoke.subprocess, 'run', side_effect=run), \
                patch.object(ci_smoke, 'minimum_version', return_value='26.0'), \
                contextlib.redirect_stdout(log):
            ci_smoke.main(oldest=True)
        return calls, log.getvalue()

    def test_review_946992656_the_app_is_launched_on_the_oldest_supported_ipados(self):
        devices = installed('26-0', '26-5', '27-2')
        self.assertEqual(ci_smoke.smoke_runtimes(devices, '26.0'), [PREFIX + '26-0', PREFIX + '27-2'])
        calls, log = self.run_oldest(devices)
        self.assertEqual(calls[1], ['xcrun', 'simctl', 'create', 'yebisu CI smoke', 'ipad-pro-13', PREFIX + '26-0'])
        self.assertEqual([Path(call[1]).name for call in calls if call[0] != 'xcrun'], ['smoke-check.py'])
        self.assertEqual(calls[-1], ['xcrun', 'simctl', 'delete', 'oldest-udid'])
        self.assertNotIn('::warning::', log)

    def test_runtimes_below_the_minimum_and_without_an_ipad_are_not_the_oldest(self):
        devices = {**installed('18-6', '26-2', '26-10', '27-2'), PREFIX + '26-1': [{**IPAD, 'name': 'iPhone 17'}]}
        self.assertEqual(ci_smoke.smoke_runtimes(devices, '26.0'), [PREFIX + '26-2', PREFIX + '27-2'])
        self.assertEqual(ci_smoke.smoke_runtimes(installed('26', '27-2'), '26.0')[0], PREFIX + '26')
        with self.assertRaisesRegex(RuntimeError, 'iOS 26.0 or later'):
            ci_smoke.smoke_runtimes(installed('18-6'), '26.0')

    def test_a_missing_minimum_runtime_is_said_and_one_runtime_is_not_run_twice(self):
        calls, log = self.run_oldest(installed('26-5', '27-2'))
        self.assertIn('::warning::CI SMOKE no iOS 26.0 runtime is installed', log)
        self.assertIn(PREFIX + '26-5', calls[1])
        calls, log = self.run_oldest(installed('27-2'))
        self.assertEqual(len(calls), 1, 'only the listing: the newest run covers it')
        self.assertIn('no iOS 26.0 runtime is installed', log)

    def test_the_minimum_is_the_one_the_bundle_declares(self):
        self.assertRegex(ci_smoke.minimum_version(), r'^[0-9]+(\.[0-9]+)*$')
        self.assertIn(f'<string>{ci_smoke.minimum_version()}</string>', (HERE / 'Info.plist').read_text())

    def test_the_hosted_job_runs_it_every_night(self):
        workflow = (HERE.parents[1] / '.github/workflows/ci.yml').read_text()
        step = workflow.split('- name: Launch on the oldest supported iPadOS\n', 1)[1].split('- name:', 1)[0]
        self.assertIn("if: github.event_name == 'schedule' || github.event_name == 'workflow_dispatch'", step)
        self.assertIn('run: just guarded python3 scripts/ios/ci-smoke.py --oldest', step)

    def test_a_run_that_hangs_ends_before_the_job_does(self):
        workflow = (HERE.parents[1] / '.github/workflows/ci.yml').read_text()
        step = workflow.split('- name: Launch on the oldest supported iPadOS\n', 1)[1].split('- name:', 1)[0]
        limit = re.search(r'^ +timeout-minutes: (\d+)$', step, re.M)
        self.assertIsNotNone(limit, 'without its own limit the job is cancelled and keeps no log')
        # Main's first two steps took up to 32 of the job's 75 minutes, a slow runner's 40.
        self.assertLessEqual(int(limit[1]), 75 - 40 - 10)
        # The run ends itself first: 2 minutes for the Simulator's log and 3 for its shutdown and deletion.
        self.assertLessEqual(ci_smoke.OLDEST_SECONDS, (int(limit[1]) - 5) * 60)

    def test_the_evidence_of_the_other_checks_is_uploaded_before_it(self):
        """Run 53215829720: from this step on no upload ended, and the job lost everything it had."""
        workflow = (HERE.parents[1] / '.github/workflows/ci.yml').read_text()
        job = workflow.split('\n  simulator-smoke:\n', 1)[1].split('\n  check-linux:\n', 1)[0]
        oldest = job.index('- name: Launch on the oldest supported iPadOS\n')
        for name in ('p12-native-menu-evidence', 'simulator-smoke-evidence'):
            self.assertLess(job.index(f'name: {name}\n'), oldest)
        own = job.index('name: oldest-ipados-evidence\n')
        self.assertLess(oldest, own)
        self.assertIn('target/disk.log\n', job[own:])


class LimitTests(unittest.TestCase):
    def run_limited(self, code, **limits):
        log = io.StringIO()
        error = None
        with contextlib.redirect_stdout(log):
            try:
                ci_smoke.run_limited([sys.executable, '-c', code], dict(os.environ), **limits)
            except subprocess.SubprocessError as raised:
                error = raised
        return error, log.getvalue()

    def test_a_run_that_does_not_end_is_ended_with_everything_it_started(self):
        with tempfile.TemporaryDirectory() as directory:
            pids = Path(directory) / 'pids'
            code = ('import os, subprocess, sys, time\n'
                    "child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(600)'])\n"
                    f"open({str(pids)!r}, 'w').write(f'{{os.getpid()}} {{child.pid}}')\n"
                    'time.sleep(600)\n')
            error, log = self.run_limited(code, limit=4, every=2)
            self.assertIsInstance(error, subprocess.TimeoutExpired)
            self.assertGreaterEqual(log.count('processes='), 2, log)
            for pid in map(int, pids.read_text().split()):
                self.assertFalse(alive(pid), f'{pid} still runs')

    def test_a_run_that_ends_reports_its_own_result(self):
        self.assertEqual(self.run_limited('pass', limit=60, every=60), (None, ''))
        error, _ = self.run_limited('raise SystemExit(3)', limit=60, every=60)
        self.assertEqual(error.returncode, 3)


def alive(pid):
    """Whether `pid` runs; a killed one that nobody has waited for yet does not."""
    for _ in range(100):
        state = subprocess.run(['ps', '-o', 'stat=', '-p', str(pid)], capture_output=True, text=True).stdout.strip()
        if not state or state.startswith('Z'):
            return False
        time.sleep(0.05)
    return True


if __name__ == '__main__':
    unittest.main()
