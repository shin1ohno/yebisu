"""Coordinator command and persistent status tests; no physical device."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("history-device.py")


class CoordinatorTests(unittest.TestCase):
    def test_unique_status_survives_process_and_run_refuses_until_collector_exists(self):
        with tempfile.TemporaryDirectory() as root:
            def invoke(*args):
                return subprocess.run([sys.executable, "-I", "-B", str(SCRIPT), *args],
                                      text=True, capture_output=True, timeout=10,
                                      env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"})
            first = invoke("preflight", "--root", root)
            second = invoke("preflight", "--root", root)
            self.assertNotEqual(first.returncode, 0)
            self.assertNotEqual(second.returncode, 0)
            path = first.stderr.splitlines()[0]
            self.assertNotEqual(path, second.stderr.splitlines()[0])
            result = invoke("status", "--run-dir", path)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout)["returns"], 0)
            rejected = invoke("run", "--run-dir", path)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("no device action", rejected.stderr)
            self.assertIn("real M5 calibration are pending", rejected.stderr)
            self.assertFalse((Path(path) / "bundle.json").exists())
            recorded = json.loads(invoke("status", "--run-dir", path).stdout)
            self.assertEqual(recorded["phase"], "incomplete")
            self.assertIn("no device action", recorded["failure"])
            (Path(path) / "install-status.json").write_text(json.dumps({
                "complete": False, "error": "device install exited 1",
                "owner_action": "rerun the install step",
            }))
            failed = json.loads(invoke("status", "--run-dir", path).stdout)
            self.assertIn("device install exited 1", failed["failure"])
            self.assertEqual(failed["owner_action"], "rerun the install step")

    def test_missing_status_is_not_reported_as_success(self):
        with tempfile.TemporaryDirectory() as root:
            result = subprocess.run([sys.executable, "-I", "-B", str(SCRIPT), "status",
                                     "--run-dir", root], capture_output=True, text=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("status is missing", result.stderr)
