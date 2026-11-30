"""Install adapter tests: synthetic CoreDevice-shaped data, no device use."""

import hashlib
import json
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest

import history_device_capture as capture


class DeviceSelectionTests(unittest.TestCase):
    def test_offline_sample_does_not_count_as_ready(self):
        device = {"ddi_available": False, "connection_state": "disconnected",
                  "tunnel": "disconnected", "udid": "TEST-UDID"}
        offline = "== Devices ==\nmini (OTHER)\n== Devices Offline ==\nM5 (27.3) (TEST-UDID)\n"
        with self.assertRaisesRegex(capture.CaptureError, "services are unavailable"):
            capture.check_device_readiness(device, offline)
        with self.assertRaisesRegex(capture.CaptureError, "not uniquely online"):
            capture.xctrace_online(offline, "TEST-UDID")
        # The online variant is synthetic; real online confirmation is pending.
        online = "== Devices ==\nM5 (27.3) (TEST-UDID)\n== Devices Offline ==\n"
        ready = {**device, "ddi_available": True, "connection_state": "connected", "tunnel": "connected"}
        capture.check_device_readiness(ready, online)
        with self.assertRaisesRegex(capture.CaptureError, "not uniquely online"):
            capture.check_device_readiness(ready, online + "M5 (27.3) (TEST-UDID)\n")

    def test_selection_uses_retained_current_coredevice_listing(self):
        fixture = Path(__file__).with_name("fixtures") / "history-device/device-list.json"
        with tempfile.TemporaryDirectory() as root:
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
                Path(argv[argv.index("--json-output") + 1]).write_text(fixture.read_text())
                return subprocess.CompletedProcess(argv, 0, "", "")
            selected = capture.select_device(root, "M5", runner=runner)
            self.assertEqual(selected["name"], "M5")
            self.assertEqual(len(calls), 1)
            self.assertTrue((Path(root) / "devices.json").is_file())
            self.assertTrue(json.loads((Path(root) / "device-selection.json").read_text())["complete"])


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


class BuildTests(unittest.TestCase):
    def test_build_uses_isolated_target_and_rejects_substituted_bundle(self):
        with tempfile.TemporaryDirectory() as root:
            base = Path(root)
            source, run = base / "source", base / "run"
            source.mkdir()
            run.mkdir()
            calls = []
            tamper = [False]
            def runner(argv, **options):
                calls.append(argv)
                target = Path(options["env"]["CARGO_TARGET_DIR"])
                app = target / "aarch64-apple-ios/release/yebisu.app"
                app.mkdir(parents=True)
                executable, plist = app / "yebisu", app / "Info.plist"
                executable.write_bytes(b"signed binary")
                plist.write_bytes(plistlib.dumps({"YebisuHistoryGitSHA": "a" * 40,
                                                  "YebisuHistoryForkRevision": "b" * 40}))
                receipt = {"app": str(app), "bundle_id": "com.shin1ohno.yebisu",
                           "app_sha": "a" * 40, "fork_revision": "b" * 40,
                           "executable_sha256": hashlib.sha256(executable.read_bytes()).hexdigest(),
                           "plist_sha256": hashlib.sha256(plist.read_bytes()).hexdigest()}
                (Path(options["env"]["YEBISU_HISTORY_BUILD_DIR"]) / "build-signed.json").write_text(json.dumps(receipt))
                if tamper[0]:
                    executable.write_bytes(b"substituted")
                return subprocess.CompletedProcess(argv, 0, str(app) + "\n", "")
            result = capture.build_app(run, source, "TEAMID1234", runner=runner)
            self.assertTrue(result["complete"])
            self.assertEqual(len(calls), 1)
            self.assertIn("--release", calls[0])
            self.assertNotIn("--dev", calls[0])
            with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                capture.build_app(run, source, "TEAMID1234", runner=runner)
            second = base / "second"
            second.mkdir()
            tamper[0] = True
            with self.assertRaisesRegex(capture.CaptureError, "differs from build receipt"):
                capture.build_app(second, source, "TEAMID1234", runner=runner)
            self.assertFalse(json.loads((second / "build-status.json").read_text())["complete"])
