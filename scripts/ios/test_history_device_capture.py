"""Install adapter tests: synthetic CoreDevice-shaped data, no device use."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest

import history_device_capture as capture


class InstallTests(unittest.TestCase):
    def run_case(self, response, exit_code):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "run"
            run.mkdir()
            app = Path(root) / "yebisu.app"
            app.mkdir()
            calls = []

            def runner(argv, **options):
                calls.append((argv, options))
                Path(argv[argv.index("--json-output") + 1]).write_text(json.dumps(response))
                return subprocess.CompletedProcess(argv, exit_code, "stdout", "stderr")

            if exit_code == 0 and response.get("error") is None:
                result = capture.install_app(run, "DEVICE-ID", app, runner=runner)
                self.assertTrue(result["complete"])
            else:
                with self.assertRaises(capture.CaptureError):
                    capture.install_app(run, "DEVICE-ID", app, runner=runner)
            self.assertEqual(len(calls), 1)
            argv, options = calls[0]
            self.assertEqual(argv, ["xcrun", "devicectl", "device", "install", "app",
                                    "--device", "DEVICE-ID", str(app), "--json-output",
                                    str(run / "install.json")])
            self.assertEqual(options["timeout"], 600)
            self.assertEqual(json.loads((run / "install.json").read_text()), response)
            receipt = json.loads((run / "install-status.json").read_text())
            self.assertEqual(receipt["exit_code"], exit_code)
            return receipt

    def test_success_retains_the_single_install_receipt(self):
        receipt = self.run_case({"info": {"outcome": "success"},
                                 "result": {"installedApplications": [{"bundleID": "com.shin1ohno.yebisu"}]}}, 0)
        self.assertIsNone(receipt["owner_action"])

    def test_3002_is_a_failure_and_never_retried(self):
        receipt = self.run_case({"info": {"outcome": "failure"},
                                 "error": {"code": 3002, "domain": "com.apple.dt.CoreDeviceError"}}, 1)
        self.assertFalse(receipt["complete"])
        self.assertIn("CoreDevice error 3002", receipt["error"])
        self.assertEqual(receipt["owner_action"], "rerun the install step")

    def test_error_json_fails_even_when_exit_is_zero(self):
        receipt = self.run_case({"error": {"code": 3002}}, 0)
        self.assertFalse(receipt["complete"])

    def test_missing_receipt_is_durable_failure(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "run"
            run.mkdir()
            app = Path(root) / "yebisu.app"
            app.mkdir()
            def runner(argv, **_options):
                return subprocess.CompletedProcess(argv, 0, "", "")
            with self.assertRaisesRegex(capture.CaptureError, "did not retain JSON"):
                capture.install_app(run, "DEVICE-ID", app, runner=runner)
            status = json.loads((run / "install-status.json").read_text())
            self.assertFalse(status["complete"])
            self.assertEqual(status["owner_action"], "rerun the install step")

    def test_existing_receipt_is_never_overwritten(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "run"
            run.mkdir()
            app = Path(root) / "yebisu.app"
            app.mkdir()
            (run / "install.json").write_text("previous")
            with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                capture.install_app(run, "DEVICE-ID", app)
            self.assertEqual((run / "install.json").read_text(), "previous")
