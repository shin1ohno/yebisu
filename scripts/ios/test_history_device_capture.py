"""Install adapter tests: synthetic CoreDevice-shaped data, no device use."""

import hashlib
import importlib.util
import json
import os
import socket
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import history_device_capture as capture
import history_device_coordinator as coordinator
import history_device_recorder as recorder


class HostFixtureCommandTests(unittest.TestCase):
    def test_cleanup_adapter_keeps_receipts_and_uses_allocated_probe(self):
        spec = importlib.util.spec_from_file_location("history_device_cli", Path(__file__).with_name("history-device.py"))
        cli_module = importlib.util.module_from_spec(spec); spec.loader.exec_module(cli_module)
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            manifest = {"run_id":"run-1", "host":"host", "core_session":"own", "fixture_script":"/owned/fixture.py",
                        "case":"matrix", "case_id":"matrix-1x120", "panes":1, "columns":120, "emitted_rows":60000, "fixture_timeout":7860}
            namespace = {"host_run_dir":"/owned", "host_runtime_dir":"/owned/runtime", "host_state_dir":"/owned/state",
                         "host_socket":"/owned/runtime/herdr-core/own.sock", "core_session":"own",
                         "expected_host_core":{"core_id":"a" * 32}}
            allocation = {"host_exec_prefix":[]}; name = "history-run-1-0"
            command = ["python3", "-I", "-B", "/owned/fixture.py", "run", "--receipt", "/owned/fixture-run-1-0.json",
                       "--run-id", "run-1", "--columns", "120", "--rows", "60000", "--timeout", "7860"]
            calls, live, removed = [], [True], [False]
            class FakeCapture:
                CaptureError = capture.CaptureError
                @staticmethod
                def run_literal(_prefix, argv, receipt, **_kwargs):
                    args = argv[argv.index("own") + 1:]; calls.append(args)
                    if args[0] == "ls": value = {"terminals":[] if removed[0] else [{"address":"t1", "name":name}]}
                    elif args[0] == "get": value = {"address":"t1", "name":name, "state":"live" if live[0] else "finished", "argv":command,
                        "labels":{"yebisu.history.run":"run-1", "yebisu.history.role":"target"}}
                    elif args[0] == "kill": live[0] = False; value = {"state":"finished"}
                    else: removed[0] = True; value = {"removed":name}
                    Path(receipt).write_text(json.dumps({"argv":argv, "stdout":json.dumps(value)}))
                    return json.dumps(value)
            bundle = cli_module.bundle_module()
            with mock.patch.object(cli_module._runtime, "validate_allocation", return_value=allocation), \
                 mock.patch.object(cli_module._runtime, "app_manifest", return_value=manifest), \
                 mock.patch.object(cli_module._runtime, "matrix_cases", return_value=[]), \
                 mock.patch.object(bundle, "validate_host_namespace", return_value=namespace), \
                 mock.patch.object(cli_module._runtime, "bundle_module", return_value=bundle), \
                 mock.patch.object(cli_module._runtime, "allocated_core_status", return_value={"identity":{"core_id":"a" * 32}}) as probe:
                result = cli_module.cleanup_fixtures(run, allocation, manifest, capture=FakeCapture)
            self.assertTrue(result["complete"])
            self.assertGreaterEqual(probe.call_count, 4)
            self.assertEqual(json.loads((run / "fixture-cleanup-run-1.json").read_text())["cleaned"], [name])
            self.assertTrue(all(args[-1] == name for args in calls if args[0] in ("kill", "rm")))
            self.assertTrue(list(run.glob("fixture-cleanup-command-*.json")))

    def test_host_command_uses_owner_namespace_and_strips_inherited_selectors(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root); runtime = root / "runtime"; state = root / "state"
            runtime.mkdir(mode=0o700); state.mkdir(mode=0o700)
            sockets = runtime / "herdr-core"; sockets.mkdir(mode=0o700)
            endpoint = sockets / "owned.sock"
            server = socket.socket(socket.AF_UNIX); self.addCleanup(server.close)
            old = os.getcwd()
            try:
                os.chdir(sockets); server.bind(endpoint.name); server.listen(4)
            finally:
                os.chdir(old)
            fakebin = root / "bin"; fakebin.mkdir(mode=0o700)
            fake = fakebin / "hc"
            fake.write_text('#!/usr/bin/env python3\nimport json,os,sys\nprint(json.dumps({"argv":sys.argv[1:],"selectors":{k:v for k,v in os.environ.items() if k.startswith(("HC_","HERDR_"))}}))\n')
            fake.chmod(0o700)
            args = [sys.executable, "-I", "-B", "-c", coordinator.HOST_HC_COMMAND, str(root), str(runtime), str(state),
                    str(endpoint), "owned", "get", "--json", "history-run-1-0"]
            env = {**os.environ, "PATH":str(fakebin) + os.pathsep + os.environ["PATH"],
                   "HC_SCOPE":"leak", "HERDR_SECRET":"leak"}
            result = subprocess.run(args, env=env, capture_output=True, text=True, timeout=10, check=False)
            self.assertEqual(result.returncode, 0, result.stderr)
            result = json.loads(result.stdout)
            self.assertEqual(result["argv"], ["get", "--json", "history-run-1-0"])
            self.assertEqual(result["selectors"], {"HC_SESSION":"owned"})
            runtime.chmod(0o755)
            result = subprocess.run(args, env=env, capture_output=True, text=True, timeout=10, check=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("namespace is not owner-only", result.stderr)


class LiteralWrapperTests(unittest.TestCase):
    def test_wrapper_timeout_is_bounded_and_passed_to_runner(self):
        with tempfile.TemporaryDirectory() as root:
            receipt = Path(root) / "receipt.json"
            calls = []
            def runner(argv, **kwargs):
                calls.append(kwargs["timeout"])
                return subprocess.CompletedProcess(argv, 0, "ok", "")
            self.assertEqual(capture.run_literal([], ["true"], receipt, runner=runner, timeout=600), "ok")
            self.assertEqual(calls, [600])
            for timeout in (0, 601, True):
                with self.assertRaises(capture.CaptureError):
                    capture.run_literal([], ["true"], Path(root) / "invalid.json", runner=runner, timeout=timeout)
            self.assertEqual(calls, [600])

    def test_empty_and_literal_wrapper_preserve_metacharacters(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            capture.verify_literal_prefix([], root / "local.json")
            wrapper = root / "wrapper.py"
            wrapper.write_text("import os,sys\nos.execvp(sys.argv[1],sys.argv[1:])\n")
            capture.verify_literal_prefix([sys.executable, str(wrapper)], root / "wrapper.json")
            with self.assertRaisesRegex(capture.CaptureError, "ssh"):
                capture.literal_argv(["/usr/bin/ssh", "host"], ["true"])
            with self.assertRaisesRegex(capture.CaptureError, "ssh"):
                capture.literal_argv(["env", "ssh", "host"], ["true"])
            with self.assertRaisesRegex(capture.CaptureError, "shell-command"):
                capture.literal_argv(["bash", "-c", "exec $*"], ["true"])

    def test_wrapper_failure_keeps_its_output(self):
        with tempfile.TemporaryDirectory() as root:
            receipt = Path(root) / "failure.json"
            with self.assertRaisesRegex(capture.CaptureError, "exited 7"):
                capture.run_literal([], [sys.executable, "-c", "import sys;print('retained');sys.exit(7)"], receipt)
            data = json.loads(receipt.read_text())
            self.assertEqual(data["exit_code"], 7)
            self.assertIn("retained", data["stdout"])


class TextTransferTests(unittest.TestCase):
    def test_binary_bundle_is_inventoried_but_not_copied(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            artifact = root / "sample.trace"
            artifact.mkdir()
            (artifact / "data.bin").write_bytes(b"\0\xffbinary")
            result = capture.inventory_binary_directory(root, str(artifact), "main-trace", [])
            self.assertEqual(result["device_path"], str(artifact))
            self.assertEqual(result["files"][0]["sha256"], hashlib.sha256(b"\0\xffbinary").hexdigest())
            self.assertTrue((root / "inventory-main-trace.json").is_file())
            self.assertFalse((root / "main-trace").exists())

    def test_local_copy_preserves_hash_and_rejects_binary(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            source = root / "source.json"
            source.write_bytes(b'{"text":"value"}\n')
            result = capture.pull_text(root, str(source), root / "copy.json", "", [])
            self.assertEqual((root / "copy.json").read_bytes(), source.read_bytes())
            self.assertEqual(result["sha256"], hashlib.sha256(source.read_bytes()).hexdigest())
            self.assertEqual(result["pages"], 1)
            binary = root / "binary.json"
            binary.write_bytes(b"abc\0def")
            with self.assertRaisesRegex(capture.CaptureError, "binary"):
                capture.pull_text(root, str(binary), root / "bad.json", "", [])
            manifest = json.loads((root / "transfer-manifest.json").read_text())
            self.assertEqual([row["complete"] for row in manifest], [True, False])
            with self.assertRaises(capture.CaptureError):
                capture.pull_text(root, str(root / "missing.json"), root / "missing-copy.json", "", [])
            self.assertFalse(json.loads((root / "transfer-manifest.json").read_text())[-1]["complete"])

    def test_pages_across_cap_and_rejects_short_or_bad_hash(self):
        fixture = Path(__file__).with_name("fixtures") / "history-device/two-lines-probe.json"
        first_page = json.loads(fixture.read_text())
        second_text = "y" * (5 * 1024 * 1024) + "\n"
        total = first_page["text"].encode() + second_text.encode()
        digest = hashlib.sha256(total).hexdigest()
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            behavior = {"short": False, "hash": digest}
            def runner(argv, **_options):
                if argv[:3] == ["hc", "file", "read"]:
                    offset = int(argv[argv.index("--offset") + 1])
                    page = first_page if offset == 1 else {"first": 2, "last": 2, "lines": 2, "text": second_text}
                    if offset == 2 and behavior["short"]:
                        page = {**page, "text": second_text[:-10]}
                    return subprocess.CompletedProcess(argv, 0, json.dumps(page), "")
                if "-c" in argv and "wc" in argv:
                    output = f"{len(total)} /remote/evidence.json\n"
                elif "-l" in argv and "wc" in argv:
                    output = "2 /remote/evidence.json\n"
                else:
                    output = f'{behavior["hash"]}  /remote/evidence.json\n'
                return subprocess.CompletedProcess(argv, 0, output, "")
            result = capture.pull_text(root, "/remote/evidence.json", root / "ok.json", "mini", ["wrapper"], runner=runner)
            self.assertEqual(result["pages"], 2)
            self.assertEqual((root / "ok.json").read_bytes(), total)
            behavior["short"] = True
            with self.assertRaisesRegex(capture.CaptureError, "mismatch"):
                capture.pull_text(root, "/remote/evidence.json", root / "short.json", "mini", ["wrapper"], runner=runner)
            behavior.update(short=False, hash="0" * 64)
            with self.assertRaisesRegex(capture.CaptureError, "mismatch"):
                capture.pull_text(root, "/remote/evidence.json", root / "hash.json", "mini", ["wrapper"], runner=runner)
            self.assertFalse((root / "short.json").exists())
            self.assertFalse((root / "hash.json").exists())

    def test_single_oversized_line_keeps_probe_error(self):
        fixture = Path(__file__).with_name("fixtures") / "history-device/large-line-probe.err"
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            def runner(argv, **_options):
                if argv[:3] == ["hc", "file", "read"]:
                    return subprocess.CompletedProcess(argv, 1, "", fixture.read_text())
                if "-c" in argv and "wc" in argv:
                    value = "8388709 file\n"
                elif "-l" in argv and "wc" in argv:
                    value = "2 file\n"
                else:
                    value = "0" * 64 + "  file\n"
                return subprocess.CompletedProcess(argv, 0, value, "")
            with self.assertRaisesRegex(capture.CaptureError, "page failed"):
                capture.pull_text(root, "/remote/evidence.json", root / "fail.json", "mini", ["wrapper"], runner=runner)
            error = json.loads((root / "transfer-1-page-error.json").read_text())
            self.assertIn("line 1 is over 8 MB", error["stderr"])

class DeviceSelectionTests(unittest.TestCase):
    def test_offline_sample_does_not_count_as_ready(self):
        device = {"ddi_available": False, "connection_state": "disconnected",
                  "tunnel": "disconnected", "udid": "TEST-UDID"}
        offline = "== Devices ==\nmini (OTHER)\n== Devices Offline ==\nM5 (27.3) (TEST-UDID)\n"
        with self.assertRaisesRegex(capture.CaptureError, "services are unavailable"):
            capture.check_listed_readiness(device, offline)
        with self.assertRaisesRegex(capture.CaptureError, "not uniquely online"):
            capture.xctrace_online(offline, "TEST-UDID")
        # The online variant is synthetic; real online confirmation is pending.
        online = "== Devices ==\nM5 (27.3) (TEST-UDID)\n== Devices Offline ==\n"
        ready = {**device, "ddi_available": True, "connection_state": "connected", "tunnel": "connected"}
        capture.check_listed_readiness(ready, online)
        with self.assertRaisesRegex(capture.CaptureError, "not uniquely online"):
            capture.check_listed_readiness(ready, online + "M5 (27.3) (TEST-UDID)\n")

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


class CoreIdentityTests(unittest.TestCase):
    def setUp(self):
        fixture = Path(__file__).with_name("fixtures") / "history-device/core-status.json"
        self.sample = json.loads(fixture.read_text())

    def test_real_shape_identity_and_continuity(self):
        first = capture.core_identity(self.sample, 1_700_000_000_000, "sanitized-core")
        self.assertEqual(first["started_ms"], 1_699_999_700_000)
        later = capture.core_identity({**self.sample, "uptime_ms": 310000}, 1_700_000_010_000, "sanitized-core")
        capture.check_core_continuity(first, later, 10000)
        for changed in ({**later, "pid": 2}, {**later, "holder_instance": "other"},
                        {**later, "uptime_ms": 9999}, {**later, "uptime_ms": 200000}):
            with self.assertRaisesRegex(capture.CaptureError, "restarted"):
                capture.check_core_continuity(first, changed, 10000)
        with self.assertRaisesRegex(capture.CaptureError, "identity"):
            capture.core_identity(self.sample, 1_700_000_000_000, "another-core")
        missing = dict(self.sample)
        del missing["uptime_ms"]
        with self.assertRaisesRegex(capture.CaptureError, "identity"):
            capture.core_identity(missing, 1_700_000_000_000, "sanitized-core")

    def test_failed_command_is_not_retried_and_output_is_retained(self):
        with tempfile.TemporaryDirectory() as root:
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
                return subprocess.CompletedProcess(argv, 1, "raw failure", "error")
            with self.assertRaisesRegex(capture.CaptureError, "exited 1"):
                capture.collect_core_status(root, "preflight", ["hc", "server", "status", "--json"], None, runner=runner)
            self.assertEqual(len(calls), 1)
            self.assertEqual((Path(root) / "core-status-preflight.json").read_text(), "raw failure")
            self.assertFalse(json.loads((Path(root) / "core-status-preflight-receipt.json").read_text())["complete"])


class CalibrationTests(unittest.TestCase):
    def test_interrupted_record_is_not_retried(self):
        with tempfile.TemporaryDirectory() as root:
            calls = []
            def interrupted(argv, **_options):
                calls.append(argv)
                raise KeyboardInterrupt()
            with self.assertRaises(KeyboardInterrupt):
                capture.calibration_trace(root, "DEVICE-UDID", 42, runner=interrupted)
            self.assertFalse(json.loads((Path(root) / "calibration-status.json").read_text())["capture_complete"])
            with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                capture.calibration_trace(root, "DEVICE-UDID", 42, runner=interrupted)
            self.assertEqual(len(calls), 1)

    def test_capture_keeps_trace_and_toc_but_does_not_claim_a_verified_schema(self):
        with tempfile.TemporaryDirectory() as root:
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
                output = Path(argv[argv.index("--output") + 1])
                if argv[2] == "record":
                    output.mkdir()
                else:
                    output.write_text("<synthetic-toc />")
                return subprocess.CompletedProcess(argv, 0, "", "")
            result = capture.calibration_trace(root, "DEVICE-UDID", 42, runner=runner)
            self.assertEqual(len(calls), 2)
            self.assertEqual(calls[0][calls[0].index("--attach") + 1], "42")
            self.assertTrue(result["capture_complete"])
            self.assertFalse(result["mapping_verified"])
            self.assertTrue((Path(root) / "calibration.trace").is_dir())
            self.assertTrue((Path(root) / "calibration-toc.xml").is_file())
            with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                capture.calibration_trace(root, "DEVICE-UDID", 42, runner=runner)

    def test_record_failure_does_not_export_or_claim_calibration(self):
        with tempfile.TemporaryDirectory() as root:
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
                return subprocess.CompletedProcess(argv, 1, "", "failed")
            with self.assertRaisesRegex(capture.CaptureError, "exited 1"):
                capture.calibration_trace(root, "DEVICE-UDID", 42, runner=runner)
            self.assertEqual(len(calls), 1)
            self.assertFalse(json.loads((Path(root) / "calibration-status.json").read_text())["capture_complete"])


def registered_listener():
    class Owner:
        pid = 9
        args = ["listener"]
        def poll(self): return None
    process = Owner()
    return {"process":process, "pid":9, "argv":process.args, "run_id":"run-1", "key":"key",
            "registration":{"run_id":"run-1", "key":"key", "registered":True}}


class MainRecorderTests(unittest.TestCase):
    def test_unparented_nonnotifying_prefix_is_required_before_launch(self):
        good = ["hc","run","--json","--bg","--no-parent","--no-notify","--on","mini","--"]
        for mutation in ("parent", "notify", "explicit-parent"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as root:
                prefix = list(good)
                if mutation == "parent": prefix.remove("--no-parent")
                elif mutation == "notify": prefix.remove("--no-notify")
                else: prefix.insert(-1, "--parent=t1")
                allocation = {"recorder_time_limit":1,"device_run_dir":"/checkout/target/history-runs/run-1",
                              "device_exec_prefix":["device"],"device_machine":"mini","device_run_prefix":prefix,
                              "device_read_prefix":["hc","read"],"device_status_prefix":["hc","get","--json"],"device_remove_prefix":["hc","rm","--json"]}
                identity = {"calibrated":True,"pid":42,"udid":"udid","bundle_id":"com.shin1ohno.yebisu","executable":"yebisu"}
                calibration = {"mapping_verified":True,"pid":42,"device":"udid"}
                calls = []
                def runner(argv, **_kwargs): calls.append(argv); return subprocess.CompletedProcess(argv, 0, '', '')
                with self.assertRaises(recorder.CaptureError):
                    recorder.start_main_trace(root, allocation, "udid", 42, identity, calibration, runner=runner)
                self.assertEqual(calls, [])

    def test_remote_recorder_waits_for_natural_exit_and_never_signals(self):
        class Clock:
            value = 0
            def now(self): return self.value
            def sleep(self, seconds): self.value += seconds
        for case in ("success", "signal", "nonzero", "live", "nineteen", "address", "missing-trace", "truncated-output", "progress-error"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root)
                allocation = {"run_id":"run-1", "recorder_time_limit":1, "device_run_dir":"/checkout/target/history-runs/run-1",
                              "device_exec_prefix":["device"], "device_machine":"mini",
                              "device_run_prefix":["hc","run","--json","--bg","--no-parent","--no-notify","--on","mini","--"],
                              "device_read_prefix":["hc","read"],"device_status_prefix":["hc","get","--json"], "device_remove_prefix":["hc","rm","--json"]}
                identity = {"calibrated":True,"pid":42,"udid":"udid","bundle_id":"com.shin1ohno.yebisu","executable":"yebisu"}
                calibration = {"mapping_verified":True,"pid":42,"device":"udid"}
                calls = []
                clock = Clock()
                trace_argv = None
                gets = 0
                def runner(argv, **_kwargs):
                    nonlocal trace_argv, gets
                    calls.append(argv)
                    self.assertNotIn("kill", argv)
                    if argv[:2] == ["hc","run"]:
                        trace_argv = argv[argv.index("--") + 1:]
                        self.assertEqual(trace_argv[trace_argv.index("--notify-tracing-started") + 1], "key")
                        return subprocess.CompletedProcess(argv, 0, json.dumps({"address":"mini/t1"}), "")
                    if argv[:2] == ["hc","get"]:
                        gets += 1
                        state = "live" if gets <= 2 or case == "live" else "finished"
                        address = "mini/t2" if case == "address" and gets > 1 else "mini/t1"
                        code = 3 if case == "nonzero" and state == "finished" else (0 if state == "finished" else None)
                        signal = "SIGTERM" if case == "signal" and state == "finished" else None
                        return subprocess.CompletedProcess(argv, 0, json.dumps({"address":address,"pid":123,
                            "state":state,"exit_code":code,"signal":signal,"argv":trace_argv}), "")
                    if argv[:2] == ["hc","rm"]:
                        self.assertGreater(gets, 2, "cannot remove a live recorder")
                        return subprocess.CompletedProcess(argv, 0, '{}', '')
                    if argv[:2] == ["hc","read"]:
                        return subprocess.CompletedProcess(argv, 0, '[hc] incomplete' if case == "truncated-output" else 'recorder output', '')
                    return subprocess.CompletedProcess(argv, 0, '', '')
                started, process = recorder.start_main_trace(run, allocation, "udid", 42, identity, calibration,
                                                             runner=runner, monotonic=clock.now, listener=registered_listener())
                self.assertIsNone(process)
                def inventory(*_args):
                    if case == "missing-trace": raise recorder.CaptureError("trace is missing or unreadable")
                    return {"files":[{"path":"recorded"}]}
                def progress():
                    if case == "progress-error": raise RuntimeError("progress reader failed")
                    return 19 if case == "nineteen" else 20
                if case == "success":
                    result = recorder.wait_main_trace(run, allocation, started, process, progress, runner=runner,
                                                     monotonic=clock.now, sleep=clock.sleep, inventory=inventory)
                    self.assertTrue(result["complete"])
                else:
                    with self.assertRaises(recorder.CaptureError):
                        recorder.wait_main_trace(run, allocation, started, process, progress, runner=runner,
                                                monotonic=clock.now, sleep=clock.sleep, inventory=inventory)
                end = json.loads((run / "main-recorder-end.json").read_text())
                if case == "live":
                    self.assertEqual((end["state"], end["last_observed_state"], end["pid"]), ("failed", "live", 123))
                if case == "nineteen": self.assertEqual(end["state"], "incomplete")
                if case == "progress-error": self.assertEqual((end["state"], end["error"]), ("failed", "progress reader failed"))
                removed = [argv for argv in calls if argv[:2] == ["hc","rm"]]
                self.assertEqual(len(removed), 0 if case in ("live", "address", "truncated-output", "signal", "nonzero", "progress-error") else 1)
                self.assertTrue(all(argv[-1] == "mini/t1" for argv in removed))

    def test_local_recorder_keeps_its_handle_and_never_signals(self):
        class Process:
            pid = 321
            states = iter((None, 0))
            def poll(self): return next(self.states)
            def kill(self): raise AssertionError("recorder must not be killed")
            def terminate(self): raise AssertionError("recorder must not be terminated")
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            allocation = {"run_id":"run-1", "recorder_time_limit":5,"device_run_dir":str(run),"device_exec_prefix":[]}
            identity = {"calibrated":True,"pid":42,"udid":"udid","bundle_id":"com.shin1ohno.yebisu","executable":"yebisu"}
            calibration = {"mapping_verified":True,"pid":42,"device":"udid"}
            def runner(argv, **_kwargs): return subprocess.CompletedProcess(argv, 0, '', '')
            def popen(_argv, **_kwargs): return Process()
            started, process = recorder.start_main_trace(run, allocation, "udid", 42, identity, calibration,
                                                         runner=runner, popen=popen, monotonic=lambda:0, listener=registered_listener())
            result = recorder.wait_main_trace(run, allocation, started, process, lambda:20, runner=runner,
                monotonic=lambda:0, sleep=lambda _seconds:None, inventory=lambda *_args: {})
            self.assertTrue(result["complete"])


class LaunchTests(unittest.TestCase):
    def test_interrupted_launch_cannot_be_retried_silently(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            (run / "install.json").write_text(json.dumps({"result":{"launchServicesIdentifier":"installed-id"}}))
            (run / "install-status.json").write_text('{"complete":true}')
            calls = []
            def interrupted(argv, **_options):
                calls.append(argv)
                raise KeyboardInterrupt()
            with self.assertRaises(KeyboardInterrupt):
                capture.launch_app(run, "physical-id", {"run_id":"run-1"}, runner=interrupted)
            self.assertFalse(json.loads((run / "launch-status.json").read_text())["complete"])
            with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                capture.launch_app(run, "physical-id", {"run_id":"run-1"}, runner=interrupted)
            self.assertEqual(len(calls), 1)

    def test_launch_uses_installed_identifier_and_never_terminates_or_attaches_console(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            # Synthetic CoreDevice-shaped payload; the physical launch sample is pending.
            (run / "install.json").write_text(json.dumps({"result": {"launchServicesIdentifier": "installed-id"}}))
            (run / "install-status.json").write_text(json.dumps({"complete": True}))
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
                Path(argv[argv.index("--json-output") + 1]).write_text(json.dumps({"result": {"process": {"processIdentifier": 42}}}))
                return subprocess.CompletedProcess(argv, 0, "", "")
            result = capture.launch_app(run, "physical-id", {"run_id": "run-1"}, runner=runner)
            self.assertEqual(result["pid"], 42)
            self.assertFalse(result["pid_verified"])
            self.assertEqual(len(calls), 1)
            self.assertNotIn("--terminate-existing", calls[0])
            self.assertNotIn("--console", calls[0])
            self.assertEqual(calls[0][calls[0].index("--launch-persistent-identifier") + 1], "installed-id")
            environment = json.loads(calls[0][calls[0].index("--environment-variables") + 1])
            self.assertEqual(json.loads(environment["YEBISU_HISTORY_QA"])["run_id"], "run-1")

    def test_missing_install_identity_stops_before_launch(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            (run / "install.json").write_text(json.dumps({"result": {}}))
            (run / "install-status.json").write_text(json.dumps({"complete": True}))
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
            with self.assertRaisesRegex(capture.CaptureError, "launch identifier"):
                capture.launch_app(run, "physical-id", {}, runner=runner)
            self.assertFalse(calls)
            self.assertFalse(json.loads((run / "launch-status.json").read_text())["complete"])


class PreflightTests(unittest.TestCase):
    def test_runtime_identity_and_sizes_cannot_be_substituted(self):
        signed = {"bundle_id": "com.shin1ohno.yebisu", "app_sha": "a" * 40, "fork_revision": "b" * 40}
        start = {"identity": {**signed, "target": "aarch64-apple-ios"}, "architecture": "aarch64",
                 "pointer_bits": 64, "cell_bytes": 1, "row_bytes": 1}
        capture.check_start_identity(start, signed)
        with self.assertRaisesRegex(capture.CaptureError, "app_sha"):
            capture.check_start_identity({**start, "identity": {**start["identity"], "app_sha": "wrong"}}, signed)
        with self.assertRaisesRegex(capture.CaptureError, "row_bytes"):
            capture.check_start_identity({**start, "row_bytes": 0}, signed)

    def test_receipt_prefix_rejects_gaps_truncation_and_writer_drops(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "receipt.jsonl"
            first = {"kind": "run-start", "run_id": "run-1", "launch_id": "launch-1",
                     "pid": 42, "sequence": 1, "history_attached": False}
            second = {"kind": "update", "run_id": "run-1", "launch_id": "launch-1",
                      "pid": 42, "sequence": 2}
            def write(*records):
                path.write_text("".join(json.dumps(record) + "\n" for record in records))
            write(first, second)
            self.assertEqual(len(capture.parse_receipt_prefix(path, "run-1", 42)), 2)
            write(first, {**second, "sequence": 3})
            with self.assertRaisesRegex(capture.CaptureError, "sequence"):
                capture.parse_receipt_prefix(path, "run-1", 42)
            write(first, {**second, "pid": 43})
            with self.assertRaisesRegex(capture.CaptureError, "PID"):
                capture.parse_receipt_prefix(path, "run-1", 42)
            write(first, {"kind": "observation-dropped", "count": 1})
            with self.assertRaisesRegex(capture.CaptureError, "dropped"):
                capture.parse_receipt_prefix(path, "run-1", 42)
            path.write_text(json.dumps(first))
            with self.assertRaisesRegex(capture.CaptureError, "truncated"):
                capture.parse_receipt_prefix(path, "run-1", 42)

    def test_probes_retain_raw_data_without_claiming_unseen_formats_are_verified(self):
        with tempfile.TemporaryDirectory() as root:
            build = Path(root) / "build"
            build.mkdir()
            signed = {"bundle_id": "com.shin1ohno.yebisu", "app_sha": "a" * 40, "fork_revision": "b" * 40}
            (build / "build-signed.json").write_text(json.dumps(signed))
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
                Path(argv[argv.index("--json-output") + 1]).write_text(json.dumps({"info": {"outcome": "success"}, "result": {}}))
                if "--destination" in argv:
                    record = {"kind": "run-start", "run_id": "run-1", "launch_id": "launch-1", "pid": 42,
                              "sequence": 1, "history_attached": False, "identity": {**signed, "target": "aarch64-apple-ios"},
                              "architecture": "aarch64", "pointer_bits": 64, "cell_bytes": 1, "row_bytes": 1}
                    Path(argv[argv.index("--destination") + 1]).write_text(json.dumps(record) + "\n")
                return subprocess.CompletedProcess(argv, 0, "", "")
            result = capture.collect_preflight(root, "device-id", "run-1", 42, runner=runner)
            self.assertEqual(len(calls), 3)
            self.assertTrue(result["probes_complete"])
            self.assertFalse(result["process_format_verified"])
            self.assertFalse(result["crash_format_verified"])
            self.assertTrue((Path(root) / "history-start.jsonl").is_file())

    def test_crash_inventory_failure_stops_before_copy(self):
        with tempfile.TemporaryDirectory() as root:
            calls = []
            def runner(argv, **_options):
                calls.append(argv)
                Path(argv[argv.index("--json-output") + 1]).write_text(json.dumps({"info": {"outcome": "success"}, "result": {}}))
                return subprocess.CompletedProcess(argv, 1 if len(calls) == 2 else 0, "", "failure")
            with self.assertRaisesRegex(capture.CaptureError, "preflight probe failed"):
                capture.collect_preflight(root, "device-id", "run-1", 42, runner=runner)
            self.assertEqual(len(calls), 2)
            self.assertFalse(json.loads((Path(root) / "preflight-status.json").read_text())["probes_complete"])


class InstallTests(unittest.TestCase):
    def run_case(self, response, exit_code):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root).resolve()
            run = root / "run"
            run.mkdir()
            app = root / "yebisu.app"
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
            base = Path(root).resolve()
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
                plist.write_bytes(plistlib.dumps({"CFBundleIdentifier": "com.shin1ohno.yebisu",
                                                  "YebisuHistoryBuildTarget": "aarch64-apple-ios",
                                                  "YebisuHistoryGitSHA": "a" * 40,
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
            self.assertEqual(calls[0][:3], [sys.executable, str(source / "scripts/guarded.py"), "bash"])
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

class UncalibratedSyntheticAdapterTests(unittest.TestCase):
    """These shapes are fabricated and never establish a physical parser mapping."""

    def test_process_identity_and_wrong_pid(self):
        rows = [{"pid": 42, "bundle_id": "app.id", "executable": "Yebisu"}]
        self.assertFalse(capture.validate_synthetic_process_rows(rows, 42, "app.id", "Yebisu")["calibrated"])
        with self.assertRaisesRegex(capture.CaptureError, "PID"):
            capture.validate_synthetic_process_rows(rows, 43, "app.id", "Yebisu")
        with self.assertRaisesRegex(capture.CaptureError, "identity"):
            capture.validate_synthetic_process_rows(rows, 42, "app.id", "Other")

    def test_memory_wrong_pid_column_unit_gap_and_empty_window(self):
        rows = [{"pid": 42, "metric": "synthetic", "unit": "bytes", "time": 1.0, "bytes": 100},
                {"pid": 42, "metric": "synthetic", "unit": "bytes", "time": 2.0, "bytes": 120}]
        result = capture.validate_synthetic_memory_rows(rows, 42, "synthetic", "bytes", 1, 2, 1)
        self.assertEqual(result, {"calibrated": False, "maximum": 120})
        for pid, metric, unit, start, end, gap, reason in [
            (43, "synthetic", "bytes", 1, 2, 1, "PID"),
            (42, "other", "bytes", 1, 2, 1, "column"),
            (42, "synthetic", "KiB", 1, 2, 1, "unit"),
            (42, "synthetic", "bytes", 1, 2, .5, "gap"),
            (42, "synthetic", "bytes", 3, 4, 1, "empty"),
            (42, "synthetic", "bytes", 0, 2, 1, "coverage"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(capture.CaptureError, reason):
                capture.validate_synthetic_memory_rows(rows, pid, metric, unit, start, end, gap)

    def test_unknown_report_and_wrong_pid_are_not_zero_crashes(self):
        report = {"kind": "crash", "pid": 42, "executable": "Yebisu", "timestamp": "synthetic"}
        self.assertFalse(capture.validate_synthetic_report(report, 42, "Yebisu")["calibrated"])
        with self.assertRaisesRegex(capture.CaptureError, "unknown report"):
            capture.validate_synthetic_report({"kind": "unknown"}, 42, "Yebisu")
        with self.assertRaisesRegex(capture.CaptureError, "PID"):
            capture.validate_synthetic_report(report, 43, "Yebisu")

    def test_synthetic_inventory_rejects_unknown_or_duplicate_entries(self):
        entries = [{"name": "report.ips", "size": 10}]
        self.assertFalse(capture.validate_synthetic_inventory(entries)["calibrated"])
        for invalid in ([{}], entries * 2, [{"name": "../report", "size": 10}], None):
            with self.subTest(invalid=invalid), self.assertRaises(capture.CaptureError):
                capture.validate_synthetic_inventory(invalid)


class CompletedReceiptTests(unittest.TestCase):
    def test_freezes_primary_window_at_unique_run_end(self):
        start = {"kind": "run-start", "run_id": "run-1", "pid": 42, "launch_id": "launch-1",
                 "sequence": 1, "history_attached": False}
        end = {"kind": "run-end", "run_id": "run-1", "pid": 42, "launch_id": "launch-1",
               "sequence": 2, "completed_returns": 20}
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "receipt.jsonl"
            path.write_text("".join(json.dumps(row) + "\n" for row in (start, end)))
            self.assertEqual(len(capture.parse_completed_receipts(path, "run-1", 42)), 2)
            later = {**end, "kind": "post-gate-action", "sequence": 3}
            path.write_text("".join(json.dumps(row) + "\n" for row in (start, end, later)))
            self.assertEqual(capture.parse_completed_receipts(path, "run-1", 42), [start, end])
            for mutation in ("missing", "nineteen", "duplicate", "wrong-launch", "truncated"):
                rows = [dict(start), dict(end)]
                if mutation == "missing": rows.pop()
                elif mutation == "nineteen": rows[-1]["completed_returns"] = 19
                elif mutation == "duplicate": rows.append({**end, "sequence": 3})
                elif mutation == "wrong-launch": rows[-1]["launch_id"] = "other"
                text = "".join(json.dumps(row) + "\n" for row in rows)
                if mutation == "truncated": text = text[:-1]
                path.write_text(text)
                with self.subTest(mutation=mutation), self.assertRaises(capture.CaptureError):
                    capture.parse_completed_receipts(path, "run-1", 42)


class HistorySnapshotTests(unittest.TestCase):
    def test_owned_snapshots_are_append_only_and_preserve_failures(self):
        start = {"kind":"run-start", "run_id":"run-1", "pid":42, "launch_id":"launch-1",
                 "sequence":1, "history_attached":False}
        event = {"kind":"attachment-ready", "run_id":"run-1", "pid":42, "launch_id":"launch-1", "sequence":2}
        for mutation in (None, "rewritten", "gap", "wrong-pid", "copy-error"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as root:
                run = Path(root)
                initial = json.dumps(start) + "\n"
                (run / "history-start.jsonl").write_text(initial)
                rows = [dict(start), dict(event)]
                if mutation == "rewritten": rows[0]["extra"] = True
                elif mutation == "gap": rows[1]["sequence"] = 3
                elif mutation == "wrong-pid": rows[1]["pid"] = 43
                calls = []
                def runner(argv, **_kwargs):
                    calls.append(argv)
                    Path(argv[argv.index("--destination") + 1]).write_text("".join(json.dumps(row) + "\n" for row in rows))
                    Path(argv[argv.index("--json-output") + 1]).write_text(json.dumps({"info":{"outcome":"failure" if mutation == "copy-error" else "success"}}))
                    return subprocess.CompletedProcess(argv, 0, "", "")
                if mutation:
                    with self.assertRaises(capture.CaptureError): capture.snapshot_history(run, "device-id", "run-1", 42, 1, runner)
                else:
                    result = capture.snapshot_history(run, "device-id", "run-1", 42, 1, runner)
                    self.assertEqual(result["last_sequence"], 2)
                    self.assertTrue(result["complete"])
                self.assertEqual(len(calls), 1)
                with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                    capture.snapshot_history(run, "device-id", "run-1", 42, 1, runner)
                self.assertEqual(len(calls), 1)


class PlannedEndTests(unittest.TestCase):
    def test_matrix_case_uses_its_own_inspection_receipt(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            (run / "case-status.json").write_text('{"physical_result":"pending"}')
            (run / "launch-status.json").write_text('{"complete":true,"pid":43}')
            (run / "process-identity.json").write_text(json.dumps({"pid":43, "calibrated":True, "device":"device-id",
                "bundle_id":"com.shin1ohno.yebisu", "executable":"yebisu"}))
            inspected = {"pid":43, "device":"device-id", "trace_complete":True, "process_complete":True,
                         "crash_complete":True, "end_sequence":7}
            (run / "primary-inspection.json").write_text(json.dumps(inspected))
            calls = []
            def runner(argv, **_kwargs):
                calls.append(argv)
                if "--json-output" in argv: Path(argv[-1]).write_text('{}')
                return subprocess.CompletedProcess(argv, 0, "", "")
            validator = lambda *_args: {"calibrated":True, "absent":True}
            with self.assertRaisesRegex(capture.CaptureError, "unavailable"):
                capture.terminate_after_inspection(run, "device-id", runner=runner, exit_validator=validator)
            self.assertEqual(calls, [])
            (run / "case-inspection.json").write_text(json.dumps(inspected))
            self.assertTrue(capture.terminate_after_inspection(run, "device-id", runner=runner,
                                                               exit_validator=validator)["exit_observed"])
            self.assertEqual(calls[0][-1], "43")

    def test_owned_pid_only_after_inspection_and_exit_observation(self):
        for mutation in (None, "missing-inspection", "inspection-incomplete", "wrong-pid", "uncalibrated", "termination-fails", "exit-unverified"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as root:
                run = Path(root)
                (run / "launch-status.json").write_text(json.dumps({"complete":True, "pid":42}))
                identity = {"pid":42, "calibrated":True, "device":"device-id",
                            "bundle_id":"com.shin1ohno.yebisu", "executable":"yebisu"}
                if mutation == "wrong-pid": identity["pid"] = 43
                (run / "process-identity.json").write_text(json.dumps(identity))
                if mutation != "missing-inspection":
                    (run / "primary-inspection.json").write_text(json.dumps({"pid":42, "device":"device-id",
                        "trace_complete":True, "process_complete":True,
                        "crash_complete":mutation != "inspection-incomplete", "end_sequence":8}))
                calls = []
                def runner(argv, **_kwargs):
                    calls.append(argv)
                    if "--json-output" in argv: Path(argv[-1]).write_text('{"synthetic":true}')
                    code = int(mutation == "termination-fails" and "terminate" in argv)
                    return subprocess.CompletedProcess(argv, code, "", "")
                def validator(document, pid, owned):
                    self.assertEqual((document, pid, owned["pid"]), ({"synthetic":True}, 42, 42))
                    return {"calibrated":True, "absent":mutation != "exit-unverified"}
                check = None if mutation == "uncalibrated" else validator
                if mutation:
                    with self.assertRaises(capture.CaptureError):
                        capture.terminate_after_inspection(run, "device-id", runner=runner, exit_validator=check)
                else:
                    result = capture.terminate_after_inspection(run, "device-id", runner=runner, exit_validator=check)
                    self.assertTrue(result["exit_observed"])
                    self.assertEqual(result["reason"], "post-inspection case transition")
                if mutation in ("missing-inspection", "inspection-incomplete", "wrong-pid", "uncalibrated"):
                    self.assertEqual(calls, [])
                else:
                    self.assertEqual(calls[0], ["xcrun", "devicectl", "device", "process", "terminate",
                                                "--device", "device-id", "--pid", "42"])
                    self.assertNotIn("--kill", calls[0])
                    with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                        capture.terminate_after_inspection(run, "device-id", runner=runner, exit_validator=check)
                    self.assertEqual(len(calls), 1 if mutation == "termination-fails" else 2)

class HostConfigProbeTests(unittest.TestCase):
    @unittest.skipUnless(sys.platform.startswith("linux"), "the allocated core runs on Linux")
    def test_core_process_environment_selects_its_effective_config(self):
        import os
        with tempfile.TemporaryDirectory() as root:
            root = Path(root).resolve()
            config = root / "chosen" / "herdr-core" / "config.toml"
            config.parent.mkdir(parents=True)
            config.write_text("history_mb = 50.0\n")
            fallback = root / "different-home" / ".config" / "herdr-core" / "config.toml"
            fallback.parent.mkdir(parents=True)
            fallback.write_text("history_mb = 49.0\n")
            env = {**os.environ, "HOME": str(root / "different-home"),
                   "XDG_CONFIG_HOME": str(root / "chosen"), "TEST_PRIVATE_VALUE": "must-not-appear"}
            child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"], env=env)
            try:
                run = root / "run"; run.mkdir()
                try:
                    result = capture.collect_host_config(run, [], child.pid)
                except capture.CaptureError as error:
                    probe = json.loads((run / "host-config-command.json").read_text())
                    raise AssertionError(f"host config probe failed: {probe['stderr']}") from error
                self.assertEqual(result["config_path"], str(config))
                self.assertEqual(result["history_mb"], 50.0)
                self.assertEqual(result["config_sha256"], hashlib.sha256(config.read_bytes()).hexdigest())
                self.assertNotIn("must-not-appear", (run / "host-config-command.json").read_text())
                first = capture.collect_host_config(run, [], child.pid, phase="before-attach")
                second = capture.collect_host_config(run, [], child.pid, phase="after-returns")
                self.assertEqual(first, second)
                config.write_text("history_mb = 49.0\n")
                wrong = root / "wrong"; wrong.mkdir()
                with self.assertRaisesRegex(capture.CaptureError, "exited"):
                    capture.collect_host_config(wrong, [], child.pid)
                self.assertIn("not uniquely 50.0", json.loads((wrong / "host-config-command.json").read_text())["stderr"])
                self.assertFalse((wrong / "host-config.json").exists())
            finally:
                child.terminate()
                child.wait(timeout=5)


class TraceNotificationTests(unittest.TestCase):
    class Owner:
        def __init__(self): self.pid, self.args, self.stopped = 9, ["owner"], False
        def poll(self): return 0 if self.stopped else None
        def terminate(self): self.stopped = True
        def wait(self, timeout): return 0
        def kill(self): raise AssertionError("unexpected forced kill")

    def test_ordering_identity_timeout_and_liveness(self):
        for case in ("valid", "before", "tie", "regression", "wrong-key", "exited", "timeout", "owner"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                owner = self.Owner()
                reg = {"run_id":"run-1", "key":"real", "registered_ns":1000000,
                       "supervisor_pid":17, "listener_pid":18}
                listener = {"process":owner, "pid":9, "argv":owner.args, "run_id":"run-1", "key":"real",
                            "registration":reg, "index":0}
                if case == "owner": listener["pid"] = 8
                notification = {"run_id":"run-1", "key":"real", "count":1, "notification_ns":3000000,
                                "supervisor_pid":17, "listener_pid":18}
                if case == "before": notification["notification_ns"] = 1500000
                if case == "tie": notification["notification_ns"] = 2000000
                if case == "regression": reg["registered_ns"] = 2500000
                if case == "wrong-key": notification["key"] = "other"
                started = {"monotonic_start":0, "address":"mini/t9", "pid":42, "argv":["xctrace"]}
                detail = {"address":"mini/t9", "pid":42, "argv":["xctrace"], "created_ms":2,
                          "state":"finished" if case == "exited" else "live"}
                clock = [0]
                def sleep(value): clock[0] += value
                def read(*_args): return None if case == "timeout" else notification
                def command(_prefix, argv, *_args, **_kwargs):
                    return json.dumps([] if recorder.LISTENER_ABSENCE in argv else detail)
                with mock.patch.object(recorder, "read_listener_receipt", side_effect=read), \
                     mock.patch.object(recorder, "run_literal", side_effect=command):
                    result = recorder.wait_trace_ready(root, {"device_status_prefix":[], "device_exec_prefix":[]}, started, None, listener,
                                                       monotonic=lambda:clock[0], sleep=sleep)
                self.assertEqual(result["ready"], case == "valid")
                self.assertFalse(result["physical_ready"])
                self.assertFalse(result["calibrated"])
                self.assertEqual(owner.stopped, case != "owner")
                self.assertEqual(json.loads((Path(root) / "main-recorder-readiness.json").read_text()), result)

    def test_barrier_missing_never_starts_a_recorder(self):
        with tempfile.TemporaryDirectory() as root:
            owner, clock = self.Owner(), [0]
            def popen(argv, **_kwargs): owner.args = argv; return owner
            def sleep(value): clock[0] += value
            allocation = {"run_id":"run-1", "device_run_dir":"/owned/run-1", "device_exec_prefix":[]}
            with mock.patch.object(recorder, "read_listener_receipt", return_value=None):
                with self.assertRaisesRegex(recorder.CaptureError, "barrier timed out"):
                    recorder.start_listener(root, allocation, popen=popen, monotonic=lambda:clock[0], sleep=sleep)
            self.assertTrue(owner.stopped)

    def test_recorder_requires_registered_listener_before_launch(self):
        with tempfile.TemporaryDirectory() as root:
            allocation = {"run_id":"run-1", "recorder_time_limit":1, "device_run_dir":root, "device_exec_prefix":[]}
            identity = {"calibrated":True,"pid":42,"udid":"udid","bundle_id":"com.shin1ohno.yebisu","executable":"yebisu"}
            calibration = {"mapping_verified":True,"pid":42,"device":"udid"}
            with mock.patch.object(recorder, "run_literal") as run:
                with self.assertRaisesRegex(recorder.CaptureError, "listener must be registered"):
                    recorder.start_main_trace(root, allocation, "udid", 42, identity, calibration)
                run.assert_not_called()

    def test_barrier_receipt_precedes_recorder_launch(self):
        with tempfile.TemporaryDirectory() as root:
            owner = self.Owner()
            def popen(argv, **_kwargs): owner.args = argv; return owner
            def read(*_args):
                run_id, key, barrier = owner.args[-3:]
                return {"run_id":run_id, "key":key, "barrier":barrier, "registered":True,
                        "registered_ns":1, "supervisor_pid":17, "listener_pid":18}
            allocation = {"run_id":"run-1", "device_run_dir":"/owned/run-1", "device_exec_prefix":[]}
            with mock.patch.object(recorder, "read_listener_receipt", side_effect=read):
                listener = recorder.start_listener(root, allocation, popen=popen)
            self.assertEqual(listener["registration"]["key"], listener["key"])
            self.assertIn("-c", owner.args)
            recorder.stop_listener(listener)
            self.assertTrue(owner.stopped)

    def test_status_surfaces_uncalibrated_or_failed_notification(self):
        spec = importlib.util.spec_from_file_location("history_device_status_cli", Path(__file__).with_name("history-device.py"))
        cli = importlib.util.module_from_spec(spec); spec.loader.exec_module(cli)
        from datetime import datetime, timezone
        for error in (None, "notification timed out"):
            with self.subTest(error=error), tempfile.TemporaryDirectory() as root:
                path = Path(root)
                state = {"phase":"calibrating", "updated_at":datetime.now(timezone.utc).isoformat(),
                         "pane_counts":[], "returns":0, "owner_action":"wait", "failure":None}
                (path / "run-status.json").write_text(json.dumps(state))
                (path / "main-recorder-readiness.json").write_text(json.dumps({"physical_ready":False, "error":error}))
                observed = cli.status(path)
                self.assertEqual(observed["phase"], "incomplete")
                self.assertEqual(observed["failure"], error or "xctrace start notification is uncalibrated")
                self.assertIn("do not connect", observed["owner_action"])

    def test_preconnect_probe_refuses_a_claimed_app_hello(self):
        spec = importlib.util.spec_from_file_location("history_device_probe_cli", Path(__file__).with_name("history-device.py"))
        cli = importlib.util.module_from_spec(spec); spec.loader.exec_module(cli)
        with self.assertRaisesRegex(ValueError, "pre-connect sample cannot claim an app hello"):
            cli.allocated_core_status("/unused", "before-attach", {}, "a" * 32)
