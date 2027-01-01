"""Review 946992656: the smoke run also launches the app on the oldest iPadOS it supports."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import re
import subprocess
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
        with patch.object(ci_smoke.crash_reports, 'keep'), \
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


if __name__ == '__main__':
    unittest.main()
