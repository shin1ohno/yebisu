"""ci-remote-scene.py deletes its Simulator whatever the check says; its workflow stays off pull requests."""
import importlib.util
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('ci_remote_scene', HERE / 'ci-remote-scene.py')
ci = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci)
DEVICES = {'devices': {'com.apple.CoreSimulator.SimRuntime.iOS-27-2': [
    {'name': 'iPad Pro 13-inch (M5)', 'isAvailable': True, 'deviceTypeIdentifier': 'a.type'}]}}


class CIRemoteSceneTests(unittest.TestCase):
    def run_with(self, check):
        """(what main returns, every command)"""
        commands = []

        def run(command, **_):
            commands.append(command)
            if command[0] == 'xcrun':
                return subprocess.CompletedProcess(command, 0)
            if isinstance(check, Exception):
                raise check
            return subprocess.CompletedProcess(command, check)

        def output(command, **_):
            commands.append(command)
            return json.dumps(DEVICES) if 'list' in command else 'DEVICE\n'

        with patch.object(subprocess, 'run', run), patch.object(subprocess, 'check_output', output):
            try:
                code = ci.main()
            except OSError as error:
                code = error
        return code, commands

    def test_the_simulator_is_deleted_whatever_comes(self):
        for check in (0, 1, OSError('gone')):
            with self.subTest(check=check):
                code, commands = self.run_with(check)
                self.assertEqual(code, check)
                self.assertEqual(commands[-1], ['xcrun', 'simctl', 'delete', 'DEVICE'])

    def test_the_workflow_runs_for_no_pull_request(self):
        workflow = (HERE.parents[1] / '.github/workflows/remote-scene.yml').read_text()
        events = workflow.split('\non:\n', 1)[1].split('\npermissions:', 1)[0]
        named = [line.strip() for line in events.splitlines() if line.startswith('  ') and not line.startswith('   ')]
        self.assertEqual(named, ['push:', 'workflow_dispatch:'])
        branches = events.split("    branches:\n", 1)[1].split("    paths:\n", 1)[0]
        self.assertEqual(branches, "      - main\n")

    def test_the_paths_of_the_workflow_exist(self):
        root = HERE.parents[1]
        workflow = (root / '.github/workflows/remote-scene.yml').read_text()
        paths = workflow.split('    paths:\n', 1)[1].split('  workflow_dispatch:', 1)[0]
        for line in paths.splitlines():
            if line.strip().startswith('#'):
                continue
            path = line.strip().removeprefix("- '").removesuffix("'")
            with self.subTest(path=path):
                # GitHub reads these as more than a letter, and the path matches nothing then.
                self.assertNotRegex(path, r'[+?!\[\]]')
                self.assertTrue(list(root.glob(path.removesuffix('/**'))))


if __name__ == '__main__':
    unittest.main()
