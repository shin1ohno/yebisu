"""Coordinator command and persistent status tests; no physical device."""

import importlib.util
import json
import os
import socket
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

SCRIPT = Path(__file__).with_name("history-device.py")
SPEC = importlib.util.spec_from_file_location("history_device", SCRIPT)
history_device = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(history_device)


class CoordinatorTests(unittest.TestCase):
    def test_recorder_failure_and_stale_wait_are_visible_in_status(self):
        import time
        with tempfile.TemporaryDirectory() as root:
            run = history_device.new_run(Path(root), "run-1")
            path = run / "main-recorder-end.json"
            history_device.atomic_json(path, {"state":"failed", "error":"recorder deadline", "pid":42})
            self.assertIn("recorder deadline", history_device.status(run)["failure"])
            history_device.atomic_json(path, {"state":"waiting", "pid":42})
            old = time.time() - 130
            os.utime(path, (old, old))
            result = history_device.status(run)
            self.assertTrue(result["stale"])
            self.assertIn("recorder receipt is stale", result["stale_detail"])

    def test_host_namespace_refuses_unsafe_allocations_before_status(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "run-1"
            run.mkdir(mode=0o700)
            runtime = run / "runtime"
            state = run / "state"
            runtime.mkdir(mode=0o700)
            state.mkdir(mode=0o700)
            allocation = {"host_run_dir":str(run), "host_runtime_dir":str(runtime), "host_state_dir":str(state),
                          "host_socket":str(runtime / "herdr-core/owned.sock"), "core_session":"owned",
                          "protected_sessions":["default", "space-1795935329595", "owner"], "host_exec_prefix":[],
                          "expected_host_core":{"core_id":"a"*32,"pid":99,"holder_instance":"b"*32,"observed_at_ms":1}}
            calls = []
            def runner(argv, **kwargs):
                calls.append(argv)
                return subprocess.run(argv, **kwargs)
            for mutation in ("missing", "socket", "protected", "missing-expected", "malformed-expected"):
                bad = dict(allocation)
                if mutation == "missing": del bad["host_state_dir"]
                elif mutation == "socket": bad["host_socket"] = str(runtime / "herdr-core/other.sock")
                elif mutation == "protected": bad["core_session"] = "owner"; bad["host_socket"] = str(runtime / "herdr-core/owner.sock")
                elif mutation == "missing-expected": del bad["expected_host_core"]
                else: bad["expected_host_core"] = {"core_id":"bad","pid":99,"holder_instance":"b"*32,"observed_at_ms":1}
                with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                    history_device.allocated_core_status(run, "preflight", bad, None, runner=runner)
            self.assertEqual(calls, [])

    def test_host_namespace_rejects_symlink_escape_before_status(self):
        with tempfile.TemporaryDirectory() as root:
            parent = Path(root)
            run = parent / "run-1"; run.mkdir(mode=0o700)
            external = parent / "external"; external.mkdir(mode=0o700)
            sockets = external / "herdr-core"; sockets.mkdir(mode=0o700)
            server = socket.socket(socket.AF_UNIX)
            self.addCleanup(server.close)
            before = os.getcwd()
            try:
                os.chdir(sockets); server.bind("owned.sock"); server.listen(2)
            finally:
                os.chdir(before)
            (run / "runtime").symlink_to(external, target_is_directory=True)
            state = run / "state"; state.mkdir(mode=0o700)
            allocation = {"host_run_dir":str(run), "host_runtime_dir":str(run / "runtime"), "host_state_dir":str(state),
                          "host_socket":str(run / "runtime/herdr-core/owned.sock"), "core_session":"owned",
                          "protected_sessions":["default", "space-1795935329595", "owner"], "host_exec_prefix":[],
                          "expected_host_core":{"core_id":"a"*32,"pid":99,"holder_instance":"b"*32,"observed_at_ms":1}}
            fakebin = run / "bin"; fakebin.mkdir(mode=0o700)
            program = fakebin / "hc"
            program.write_text('#!/usr/bin/env python3\nimport json,pathlib,sys\npathlib.Path(sys.argv[0]).with_name("called").write_text("called")\n'
                'print(json.dumps({"core":{"id":"a"*32},"pid":99,"uptime_ms":1,"holder":{"current":True,"instance":"b"*32}}))\n')
            program.chmod(0o700)
            def runner(argv, **kwargs):
                return subprocess.run(argv, env={**os.environ,"PATH":str(fakebin)+os.pathsep+os.environ["PATH"]}, **kwargs)
            with self.assertRaisesRegex(ValueError, "escapes owned root"):
                history_device.allocated_core_status(run, "preflight", allocation, None, runner=runner)
            self.assertFalse((fakebin / "called").exists())

    def test_host_probe_strips_selectors_and_stops_only_detected_replacement(self):
        self._exercise_host_probe(first_mismatch=False)

    def test_host_probe_rejects_replacement_on_first_sample(self):
        self._exercise_host_probe(first_mismatch=True)

    def test_host_probe_reports_failed_replacement_cleanup(self):
        self._exercise_host_probe(first_mismatch=True, stop_fails=True)

    def _exercise_host_probe(self, first_mismatch, stop_fails=False):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "run-1"
            run.mkdir(mode=0o700)
            history_device.atomic_json(run / "run-status.json", {"run_id":"run-1", "phase":"created",
                "updated_at":"2026-11-30T00:00:00+00:00", "pane_counts":[], "returns":0,
                "owner_action":None, "failure":None})
            runtime, state = run / "runtime", run / "state"
            runtime.mkdir(mode=0o700); state.mkdir(mode=0o700)
            sockets = runtime / "herdr-core"; sockets.mkdir(mode=0o700)
            endpoint = sockets / "owned.sock"
            holder_path = sockets / "owned.holder.abc.sock"
            other_path = sockets / "owner.holder.def.sock"
            server, holder, other = socket.socket(socket.AF_UNIX), socket.socket(socket.AF_UNIX), socket.socket(socket.AF_UNIX)
            before = os.getcwd()
            try:
                os.chdir(sockets)
                server.bind(endpoint.name); server.listen(8); holder.bind(holder_path.name); holder.listen(1)
                other.bind(other_path.name); other.listen(1)
            finally:
                os.chdir(before)
            self.addCleanup(server.close); self.addCleanup(holder.close); self.addCleanup(other.close)
            fakebin = run / "bin"; fakebin.mkdir(mode=0o700)
            program = fakebin / "hc"
            program.write_text('#!/usr/bin/env python3\nimport json,os,sys\n'
                'with open(os.environ["TEST_PROBE_LOG"],"a") as f: f.write(json.dumps({"argv":sys.argv[1:],"selectors":{k:v for k,v in os.environ.items() if k.startswith(("HC_","HERDR_"))}})+"\\n")\n'
                'if sys.argv[2]=="status": print(os.environ["TEST_FAKE_STATUS"])\n'
                'else:\n if os.environ.get("TEST_STOP_FAIL")=="1": sys.exit(4)\n os.unlink(os.environ["TEST_SOCKET"]); print("{}")\n')
            program.chmod(0o700)
            allocation = {"host_run_dir":str(run), "host_runtime_dir":str(runtime), "host_state_dir":str(state),
                          "host_socket":str(endpoint), "core_session":"owned", "host_exec_prefix":[],
                          "protected_sessions":["default","space-1795935329595","owner"],
                          "expected_host_core":{"core_id":"A"*32,"pid":99999998,"holder_instance":"B"*32,"observed_at_ms":1}}
            marker = run / "calls.jsonl"
            document = {"core":{"id":"a"*32},"pid":99999998,"uptime_ms":100000,
                        "holder":{"current":True,"instance":"b"*32}}
            if first_mismatch:
                document["core"]["id"] = "c"*32
                document["pid"] = 99999997
            def runner(argv, **kwargs):
                env = {**os.environ,"PATH":str(fakebin)+os.pathsep+os.environ["PATH"],
                       "HC_SCOPE":"leak", "HC_TERMINAL_SOCKET":"leak", "HERDR_SECRET":"leak",
                       "TEST_PROBE_LOG":str(marker), "TEST_SOCKET":str(endpoint), "TEST_FAKE_STATUS":json.dumps(document),
                       "TEST_STOP_FAIL":"1" if stop_fails else "0"}
                return subprocess.run(argv, env=env, **kwargs)
            if first_mismatch:
                message = "replacement cleanup failed" if stop_fails else "boot identity changed"
                with self.assertRaisesRegex(ValueError, message):
                    history_device.allocated_core_status(run, "preflight", allocation, None, runner=runner)
                invalid = json.loads((run / "core-invalidation.json").read_text())
                self.assertEqual(invalid["phase"], "preflight")
                self.assertFalse(invalid["resume_allowed"])
                stopped = json.loads((run / "core-status-preflight.json").read_text())["stop"]
                self.assertEqual(stopped["exit_code"], 4 if stop_fails else 0)
                calls = [json.loads(line) for line in marker.read_text().splitlines()]
                self.assertEqual([item["argv"] for item in calls], [["server","status","--json"],
                                                                    ["server","stop","--json"]])
                self.assertTrue(other_path.exists())
                self.assertTrue(all(item["selectors"] == {"HC_SESSION":"owned"} for item in calls))
                with self.assertRaisesRegex(ValueError, "invalidated"):
                    history_device.allocated_core_status(run, "preflight", allocation, None, runner=runner)
                self.assertEqual(len(marker.read_text().splitlines()), 2)
                return
            first = history_device.allocated_core_status(run, "preflight", allocation, None, runner=runner)
            self.assertTrue(first["complete"])
            raw = json.loads((run / "core-status-preflight.json").read_text())
            self.assertEqual(raw["holders"], [holder_path.name])
            document["core"]["id"] = "c"*32
            document["pid"] = 99999997
            with self.assertRaisesRegex(ValueError, "boot identity changed"):
                history_device.allocated_core_status(run, "before-attach", allocation, None, runner=runner)
            raw = json.loads((run / "core-status-before-attach.json").read_text())
            self.assertEqual(raw["stop"]["exit_code"], 0)
            self.assertTrue(raw["stop"]["pid_absent"] and raw["stop"]["socket_file_absent"]
                            and raw["stop"]["socket_connect_failed"])
            self.assertTrue(other_path.exists())
            self.assertEqual(raw["holders_after"], [holder_path.name])
            self.assertIn("core invalidated at before-attach", history_device.status(run)["failure"])
            calls = [json.loads(line) for line in marker.read_text().splitlines()]
            self.assertEqual([item["argv"] for item in calls], [["server","status","--json"],
                                                                ["server","status","--json"],
                                                                ["server","stop","--json"]])
            self.assertTrue(all(item["selectors"] == {"HC_SESSION":"owned"} for item in calls))
            with self.assertRaisesRegex(ValueError, "invalidated"):
                history_device.allocated_core_status(run, "after-fill", allocation, "a"*32, runner=runner)
            self.assertEqual(len(marker.read_text().splitlines()), 3)

    def test_coordinator_collects_ordered_snapshots_without_trusting_rewritten_data(self):
        real = history_device.capture_module()
        start = {"kind":"run-start", "run_id":"run-1", "pid":42, "launch_id":"launch-1",
                 "sequence":1, "history_attached":False}
        event = {"kind":"attachment-ready", "run_id":"run-1", "pid":42, "launch_id":"launch-1", "sequence":2}
        class FakeCapture:
            CaptureError = real.CaptureError
            literal_argv = staticmethod(real.literal_argv)
            parse_receipt_prefix = staticmethod(real.parse_receipt_prefix)
            def __init__(self, rewritten): self.rewritten = rewritten; self.calls = []
            def run_literal(self, prefix, command, receipt): self.calls.append(command); return ""
            def pull_text(self, run, source, destination, machine, prefix):
                if destination.name == "history.jsonl":
                    first = dict(start)
                    if self.rewritten is True: first["extra"] = True
                    observed = {**event, "kind":"qa-background"} if self.rewritten == "background" else event
                    destination.write_text(json.dumps(first) + "\n" + json.dumps(observed) + "\n")
                elif destination.name == "status.json":
                    destination.write_text(json.dumps({"index":1,"complete":True,"last_sequence":2}))
                else: destination.write_text('{}')
        for rewritten in (False, True, "background"):
            with self.subTest(rewritten=rewritten), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "run-1"
                allocation = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned", "device":"M5",
                              "host_run_dir":str(run), "device_run_dir":"/checkout/target/history-runs/run-1",
                              "expected_app_sha":"a" * 40, "expected_fork_sha":"b" * 40, "recorder_time_limit":7200, "post_gate_reserve":600,
                              "host_exec_prefix":[], "device_exec_prefix":["hc", "exec", "--on", "mini", "--"],
                              "device_machine":"mini", "device_run_prefix":["hc", "run", "--json", "--bg", "--no-parent", "--no-notify", "--on", "mini", "--"],
                              "device_read_prefix":["hc", "read"], "device_kill_prefix":["hc", "kill"], "device_status_prefix":["hc", "get", "--json"], "device_remove_prefix":["hc", "rm", "--json"]}
                fake = FakeCapture(rewritten)
                history_device.prepare_coordinator(run, allocation, fake)
                evidence = run / "device-evidence"
                evidence.mkdir()
                (evidence / "launch-status.json").write_text('{"complete":true,"pid":42}')
                (evidence / "history-start.jsonl").write_text(json.dumps(start) + "\n")
                if rewritten:
                    reason = "backgrounded" if rewritten == "background" else "rewritten"
                    with self.assertRaisesRegex(ValueError, reason):
                        history_device.coordinate_snapshot(run, 1, fake)
                    self.assertIn(reason, history_device.status(run)["failure"])
                else:
                    self.assertEqual(history_device.coordinate_snapshot(run, 1, fake)["last_sequence"], 2)
                self.assertEqual(len(fake.calls), 1)
                with self.assertRaises(FileExistsError): history_device.coordinate_snapshot(run, 1, fake)

    def test_snapshot_dispatch_requires_the_verified_launch_pid(self):
        class FakeCapture:
            class CaptureError(Exception): pass
            def __init__(self): self.calls = []
            def snapshot_history(self, *args):
                self.calls.append(args)
                return {"complete":True,"last_sequence":3}
        with tempfile.TemporaryDirectory() as root:
            run = Path(root).resolve()
            manifest = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned",
                        "fixture_script":"/owned/run-1/history-fixture.py", "case":"primary",
                        "panes":4, "columns":200, "emitted_rows":60000, "fixture_timeout":7860}
            values = {"app-manifest.json":manifest, "launch-status.json":{"complete":True,"pid":42},
                      "device-selection.json":{"complete":True,"device":{"type":"iPad","identifier":"device-id"}},
                      "process-identity.json":{"calibrated":False,"pid":42,"device":"device-id",
                                               "bundle_id":"com.shin1ohno.yebisu","executable":"yebisu"}}
            for name, value in values.items(): history_device.atomic_json(run / name, value)
            fake = FakeCapture()
            with self.assertRaisesRegex(ValueError, "verified owned process"):
                history_device.device_history_snapshot(run, 1, fake)
            self.assertEqual(fake.calls, [])
            values["process-identity.json"]["calibrated"] = True
            history_device.atomic_json(run / "process-identity.json", values["process-identity.json"])
            self.assertTrue(history_device.device_history_snapshot(run, 1, fake)["complete"])
            self.assertEqual(fake.calls, [(run, "device-id", "run-1", 42, 1)])

    def test_calibration_capture_requires_verified_owned_pid_and_physical_device(self):
        class FakeCapture:
            class CaptureError(Exception): pass
            def __init__(self): self.calls = []
            def calibration_trace(self, run, udid, pid):
                self.calls.append((run, udid, pid))
                return {"capture_complete":True, "mapping_verified":False}
        with tempfile.TemporaryDirectory() as root:
            run = Path(root).resolve()
            values = {"device-preflight-status.json":{"capture_complete":True},
                      "launch-status.json":{"complete":True,"pid":42},
                      "device-selection.json":{"complete":True,"device":{"type":"iPad","identifier":"device-id","udid":"hardware-id"}},
                      "process-identity.json":{"pid":42,"calibrated":False,"device":"device-id",
                                               "bundle_id":"com.shin1ohno.yebisu","executable":"yebisu"}}
            for name, value in values.items(): history_device.atomic_json(run / name, value)
            fake = FakeCapture()
            with self.assertRaisesRegex(ValueError, "verified owned process"):
                history_device.device_calibration_trace(run, fake)
            self.assertEqual(fake.calls, [])
            values["process-identity.json"]["calibrated"] = True
            values["process-identity.json"]["pid"] = 43
            history_device.atomic_json(run / "process-identity.json", values["process-identity.json"])
            with self.assertRaises(ValueError): history_device.device_calibration_trace(run, fake)
            values["process-identity.json"]["pid"] = 42
            history_device.atomic_json(run / "process-identity.json", values["process-identity.json"])
            result = history_device.device_calibration_trace(run, fake)
            self.assertFalse(result["mapping_verified"])
            self.assertEqual(fake.calls, [(run, "hardware-id", 42)])

    def test_matrix_case_cli_dispatches_exact_run_and_index(self):
        with mock.patch.object(history_device, "coordinate_matrix_case", return_value={"physical_result":"pending"}) as call:
            with mock.patch("builtins.print"):
                result = history_device.main(["matrix-case", "--run-dir", "/owned/run", "--index", "2"])
            self.assertEqual(result, 0)
            call.assert_called_once_with(Path("/owned/run"), 2)

    def test_matrix_coordinator_requires_exit_and_launches_one_case_once(self):
        real = history_device.capture_module()
        class FakeCapture:
            CaptureError = real.CaptureError
            literal_argv = staticmethod(real.literal_argv)
            def __init__(self, invalid): self.invalid = invalid; self.commands = []
            def pull_text(self, run, source, destination, machine, prefix):
                destination.parent.mkdir(parents=True, exist_ok=True)
                if str(source).endswith("launch-status.json"):
                    value = {"pid":42, "complete":True}
                elif str(source).endswith("planned-end.json"):
                    value = {"pid":42, "device":"device-id", "reason":"post-inspection case transition",
                             "complete":True, "exit_observed":not self.invalid}
                elif str(source).endswith("app-manifest.json"):
                    value = self.manifest
                else:
                    value = {"capture_complete":True, "calibrated":False}
                destination.write_text(json.dumps(value))
            def run_literal(self, prefix, command, receipt, **kwargs):
                self.commands.append(command)
                if "device-case" in command:
                    self.manifest = json.loads(command[command.index("--manifest-json") + 1])
                if "rev-parse" in command: return "a" * 40
                if "--porcelain" in command: return ""
                if "show" in command: return SCRIPT.with_name("history-fixture.py").read_text()
                if "-c" in command and command[-2].endswith("history-fixture.py"):
                    import base64, hashlib
                    return hashlib.sha256(base64.b64decode(command[-1])).hexdigest()
                return ""
        for invalid in (False, True):
            with self.subTest(invalid=invalid), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "run-1"
                allocation = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned", "device":"M5",
                              "host_run_dir":str(run), "device_run_dir":"/checkout/target/history-runs/run-1",
                              "expected_app_sha":"a" * 40, "expected_fork_sha":"b" * 40, "recorder_time_limit":7200, "post_gate_reserve":600,
                              "host_exec_prefix":[], "device_exec_prefix":["hc", "exec", "--on", "mini", "--"],
                              "device_machine":"mini", "device_run_prefix":["hc", "run", "--json", "--bg", "--no-parent", "--no-notify", "--on", "mini", "--"],
                              "device_read_prefix":["hc", "read"], "device_kill_prefix":["hc", "kill"], "device_status_prefix":["hc", "get", "--json"], "device_remove_prefix":["hc", "rm", "--json"]}
                fake = FakeCapture(invalid)
                history_device.prepare_coordinator(run, allocation, fake)
                history_device.atomic_json(run / "bootstrap-status.json", {"complete":True,"device":{"identifier":"device-id"}})
                if invalid:
                    with self.assertRaisesRegex(ValueError, "exit is not verified"):
                        history_device.coordinate_matrix_case(run, 1, fake)
                    self.assertEqual(fake.commands, [])
                else:
                    result = history_device.coordinate_matrix_case(run, 1, fake)
                    self.assertEqual(result["physical_result"], "pending")
                    self.assertTrue(result["preflight_capture_complete"])
                    self.assertNotIn("complete", result)
                    self.assertEqual(len([cmd for cmd in fake.commands if "device-case" in cmd]), 1)
                with self.assertRaises(FileExistsError):
                    history_device.coordinate_matrix_case(run, 1, fake)

    def test_device_case_cli_prepares_before_single_launch_and_stops_on_failure(self):
        args = ["device-case", "--primary-dir", "/owned/primary", "--previous-dir", "/owned/previous",
                "--run-dir", "/owned/next", "--device", "device-id", "--manifest-json", '{"case":"matrix"}']
        with mock.patch.object(history_device, "prepare_matrix_case", side_effect=ValueError("previous still live")) as prepare:
            with mock.patch.object(history_device, "device_calibration_preflight") as launch, mock.patch("builtins.print"):
                self.assertEqual(history_device.main(args), 1)
                prepare.assert_called_once()
                launch.assert_not_called()
        with mock.patch.object(history_device, "prepare_matrix_case", return_value={"complete":False}) as prepare:
            with mock.patch.object(history_device, "device_calibration_preflight", return_value={"calibrated":False}) as launch:
                with mock.patch("builtins.print"):
                    self.assertEqual(history_device.main(args), 0)
                prepare.assert_called_once_with(Path("/owned/primary"), Path("/owned/previous"), Path("/owned/next"),
                                                "device-id", {"case":"matrix"})
                launch.assert_called_once_with(Path("/owned/next"), "device-id", {"case":"matrix"})

    def test_matrix_preparation_requires_previous_owned_exit_and_never_claims_physical_result(self):
        with tempfile.TemporaryDirectory() as root:
            runs = Path(root) / "target/history-runs"
            primary = runs / "primary"
            primary.mkdir(parents=True, mode=0o700)
            (primary / "build").mkdir(mode=0o700)
            (primary / "install.json").write_text('{"synthetic":true}')
            (primary / "install-status.json").write_text('{"complete":true}')
            (primary / "device-selection.json").write_text('{"complete":true}')
            (primary / "build/build-signed.json").write_text('{"synthetic":true}')
            (primary / "launch-status.json").write_text('{"complete":true,"pid":42}')
            manifest = {"run_id":"case-1", "case_id":"matrix-1x120", "host":"pro-dev", "core_session":"owned",
                        "fixture_script":"/owned/case-1/history-fixture.py", "case":"matrix",
                        "panes":1, "columns":120, "emitted_rows":60000, "fixture_timeout":7860}
            case = runs / "case-1"
            with self.assertRaises(OSError):
                history_device.prepare_matrix_case(primary, primary, case, "device-id", manifest)
            self.assertFalse(case.exists())
            end = {"pid":42, "device":"device-id", "reason":"post-inspection case transition",
                   "exit_observed":False, "complete":True}
            history_device.atomic_json(primary / "planned-end.json", end)
            with self.assertRaisesRegex(ValueError, "exit is not verified"):
                history_device.prepare_matrix_case(primary, primary, case, "device-id", manifest)
            self.assertFalse(case.exists())
            end["exit_observed"] = True
            history_device.atomic_json(primary / "planned-end.json", end)
            status = history_device.prepare_matrix_case(primary, primary, case, "device-id", manifest)
            self.assertEqual((status["phase"], status["physical_result"], status["complete"]), ("prepared", "pending", False))
            self.assertEqual(json.loads((case / "manifest.json").read_text()), manifest)
            self.assertEqual((case / "install.json").read_bytes(), (primary / "install.json").read_bytes())
            with self.assertRaisesRegex(ValueError, "paths"):
                history_device.prepare_matrix_case(primary, primary, case, "device-id", manifest)

    def test_matrix_cases_have_distinct_owned_runs_and_layouts(self):
        allocation = {"run_id":"r" * 64, "host":"pro-dev", "core_session":"owned", "device":"M5",
                      "host_run_dir":"/owned/" + "r" * 64,
                      "device_run_dir":"/checkout/target/history-runs/" + "r" * 64,
                      "expected_app_sha":"a" * 40, "expected_fork_sha":"b" * 40, "recorder_time_limit":7200, "post_gate_reserve":600,
                      "host_exec_prefix":[], "device_exec_prefix":["hc", "exec", "--on", "mini", "--"],
                      "device_machine":"mini", "device_run_prefix":["hc", "run", "--json", "--bg", "--no-parent", "--no-notify", "--on", "mini", "--"],
                      "device_read_prefix":["hc", "read"], "device_kill_prefix":["hc", "kill"], "device_status_prefix":["hc", "get", "--json"], "device_remove_prefix":["hc", "rm", "--json"]}
        cases = history_device.matrix_cases(allocation)
        self.assertEqual([(row["manifest"]["panes"], row["manifest"]["columns"]) for row in cases],
                         [(1,120), (2,120), (4,120), (1,200), (2,200)])
        self.assertEqual(len({row["manifest"]["run_id"] for row in cases}), 5)
        self.assertEqual(len({row["manifest"]["case_id"] for row in cases}), 5)
        for row in cases:
            run_id = row["manifest"]["run_id"]
            self.assertNotEqual(run_id, allocation["run_id"])
            self.assertEqual(Path(row["allocation"]["device_run_dir"]).name, run_id)
            self.assertEqual(Path(row["manifest"]["fixture_script"]).parent.name, run_id)
            self.assertEqual(row["manifest"]["emitted_rows"], 60000)

    def test_host_fixture_stage_is_exact_and_refuses_reuse(self):
        import hashlib
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            allocation = {"host_run_dir":root, "host_exec_prefix":[]}
            capture = history_device.capture_module()
            digest = history_device.stage_host_fixture(run, allocation, capture)
            self.assertEqual(digest, hashlib.sha256((run / "history-fixture.py").read_bytes()).hexdigest())
            self.assertEqual((run / "history-fixture.py").read_bytes(), SCRIPT.with_name("history-fixture.py").read_bytes())
            second = run / "second-receipts"
            second.mkdir()
            with self.assertRaises(capture.CaptureError):
                history_device.stage_host_fixture(second, allocation, capture)
            unsafe = run / "unsafe"
            unsafe.mkdir(mode=0o755)
            third = run / "third-receipts"
            third.mkdir()
            with self.assertRaises(capture.CaptureError):
                history_device.stage_host_fixture(third, {"host_run_dir":str(unsafe), "host_exec_prefix":[]}, capture)
            self.assertFalse((unsafe / "history-fixture.py").exists())

    def test_calibration_handoff_checks_checkout_and_stays_incomplete(self):
        real = history_device.capture_module()
        class FakeCapture:
            CaptureError = real.CaptureError
            literal_argv = staticmethod(real.literal_argv)
            def __init__(self, failure): self.failure = failure; self.calls = []
            def run_literal(self, prefix, command, receipt, **kwargs):
                self.calls.append(command)
                if "rev-parse" in command: return "b" * 40 if self.failure == "sha" else "a" * 40
                if "--porcelain" in command: return " M file" if self.failure == "dirty" else ""
                if "show" in command:
                    return "different source" if self.failure == "fixture" else SCRIPT.with_name("history-fixture.py").read_text()
                if "-c" in command:
                    import base64
                    import hashlib
                    return hashlib.sha256(base64.b64decode(command[-1])).hexdigest()
                if self.failure == "launch": raise self.CaptureError("launch failed")
                self.manifest = json.loads(command[command.index("--manifest-json") + 1])
                self.assert_timeout = kwargs.get("timeout")
                return ""
            def pull_text(self, run, source, destination, machine, prefix):
                destination.parent.mkdir(parents=True, exist_ok=True)
                value = self.manifest if str(source).endswith("app-manifest.json") else {"capture_complete":True,"calibrated":False}
                destination.write_text(json.dumps(value))
        for failure in (None, "sha", "dirty", "fixture", "launch"):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "run-1"
                allocation = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned", "device":"M5",
                              "host_run_dir":str(run), "device_run_dir":"/checkout/target/history-runs/run-1",
                              "expected_app_sha":"a" * 40, "expected_fork_sha":"b" * 40, "recorder_time_limit":7200, "post_gate_reserve":600,
                              "host_exec_prefix":[], "device_exec_prefix":["hc", "exec", "--on", "mini", "--"],
                              "device_machine":"mini", "device_run_prefix":["hc", "run", "--json", "--bg", "--no-parent", "--no-notify", "--on", "mini", "--"],
                              "device_read_prefix":["hc", "read"], "device_kill_prefix":["hc", "kill"], "device_status_prefix":["hc", "get", "--json"], "device_remove_prefix":["hc", "rm", "--json"]}
                fake = FakeCapture(failure)
                history_device.prepare_coordinator(run, allocation, fake)
                history_device.atomic_json(run / "bootstrap-status.json", {"complete":True, "device":{"identifier":"device-id"}})
                if failure:
                    with self.assertRaises(ValueError): history_device.start_calibration_preflight(run, fake)
                else:
                    result = history_device.start_calibration_preflight(run, fake)
                    self.assertTrue(result["capture_complete"])
                    self.assertEqual(fake.assert_timeout, 600)
                    self.assertEqual(fake.calls[-1][fake.calls[-1].index("--device") + 1], "device-id")
                self.assertFalse(json.loads((run / "calibration-handoff.json").read_text())["calibrated"])
                self.assertEqual(history_device.status(run)["phase"], "incomplete")
                with self.assertRaisesRegex(ValueError, "reuse"):
                    history_device.start_calibration_preflight(run, fake)
                if failure in ("sha", "dirty"): self.assertEqual(len(fake.calls), 2)

    def test_device_preflight_cli_passes_exact_arguments_and_rejects_bad_json(self):
        manifest = {"run_id": "run-1", "host": "pro-dev"}
        with mock.patch.object(history_device, "device_calibration_preflight", return_value={"calibrated": False}) as invoke:
            with mock.patch("builtins.print"):
                result = history_device.main(["device-preflight", "--run-dir", "/tmp/run-1",
                                              "--device", "device-id", "--manifest-json", json.dumps(manifest)])
            self.assertEqual(result, 0)
            invoke.assert_called_once_with(Path("/tmp/run-1"), "device-id", manifest)
            with mock.patch("builtins.print"):
                result = history_device.main(["device-preflight", "--run-dir", "/tmp/run-1",
                                              "--device", "device-id", "--manifest-json", "{"])
            self.assertEqual(result, 1)
            invoke.assert_called_once()

    def test_allocation_requires_explicit_literal_topology_and_owned_paths(self):
        import copy
        valid = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned", "device":"M5",
                 "host_run_dir":"/owned/run-1", "device_run_dir":"/checkout/target/history-runs/run-1",
                 "expected_app_sha":"a" * 40, "expected_fork_sha":"b" * 40, "recorder_time_limit":7200, "post_gate_reserve":600,
                 "host_exec_prefix":[], "device_exec_prefix":["hc", "exec", "--on", "mini", "--"],
                 "device_machine":"mini", "device_run_prefix":["hc", "run", "--json", "--bg", "--no-parent", "--no-notify", "--on", "mini", "--"],
                 "device_read_prefix":["hc", "read"], "device_kill_prefix":["hc", "kill"], "device_status_prefix":["hc", "get", "--json"], "device_remove_prefix":["hc", "rm", "--json"]}
        self.assertEqual(history_device.validate_allocation(valid)["device_machine"], "mini")
        self.assertEqual(history_device.app_manifest(valid)["fixture_timeout"], 7860)
        self.assertEqual(history_device.app_manifest(dict(valid, post_gate_reserve=7140))["fixture_timeout"], 14400)
        local = dict(valid, device_exec_prefix=[], device_machine="", device_run_prefix=[],
                     device_read_prefix=[], device_kill_prefix=[], device_status_prefix=[], device_remove_prefix=[])
        self.assertEqual(history_device.validate_allocation(local)["device_machine"], "")
        for mutation in ("missing-machine", "wrong-machine", "ssh", "no-kill", "traversal", "wrong-run", "missing-limit", "over-limit", "missing-reserve", "short-reserve", "oversum", "kill-status", "kill-remove", "parent", "no-notify", "explicit-parent"):
            with self.subTest(mutation=mutation):
                bad = copy.deepcopy(valid)
                if mutation == "missing-machine": del bad["device_machine"]
                elif mutation == "wrong-machine": bad["device_machine"] = ""
                elif mutation == "ssh": bad["host_exec_prefix"] = ["ssh", "host"]
                elif mutation == "no-kill": bad["device_kill_prefix"] = []
                elif mutation == "traversal": bad["host_run_dir"] = "/owned/../other"
                elif mutation == "wrong-run": bad["device_run_dir"] = "/checkout/target/history-runs/other"
                elif mutation == "missing-limit": del bad["recorder_time_limit"]
                elif mutation == "over-limit": bad["recorder_time_limit"] = 7201
                elif mutation == "missing-reserve": del bad["post_gate_reserve"]
                elif mutation == "short-reserve": bad["post_gate_reserve"] = 599
                elif mutation == "oversum": bad["post_gate_reserve"] = 7200
                elif mutation == "kill-status": bad["device_status_prefix"] = ["hc", "kill", "--json"]
                elif mutation == "kill-remove": bad["device_remove_prefix"] = ["hc", "kill", "--json"]
                elif mutation == "parent": bad["device_run_prefix"].remove("--no-parent")
                elif mutation == "no-notify": bad["device_run_prefix"].remove("--no-notify")
                elif mutation == "explicit-parent": bad["device_run_prefix"].insert(-1, "--parent=t1")
                with self.assertRaises(ValueError):
                    history_device.validate_allocation(bad)

    def test_preflight_retains_allocation_and_refuses_until_collectors_exist(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root).resolve() / "run-1"
            allocation = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned", "device":"M5",
                          "host_run_dir":str(run), "device_run_dir":"/checkout/target/history-runs/run-1",
                          "expected_app_sha":"a" * 40, "expected_fork_sha":"b" * 40, "recorder_time_limit":7200, "post_gate_reserve":600,
                          "host_exec_prefix":[], "device_exec_prefix":["hc", "exec", "--on", "mini", "--"],
                          "device_machine":"mini", "device_run_prefix":["hc", "run", "--json", "--bg", "--no-parent", "--no-notify", "--on", "mini", "--"],
                          "device_read_prefix":["hc", "read"], "device_kill_prefix":["hc", "kill"], "device_status_prefix":["hc", "get", "--json"], "device_remove_prefix":["hc", "rm", "--json"]}
            prepared, data = history_device.prepare_coordinator(run, allocation)
            self.assertEqual(prepared, run)
            self.assertIn("collectors are pending", data["failure"])
            self.assertEqual(json.loads((run / "manifest.json").read_text()), allocation)
            status = history_device.status(run)
            self.assertEqual(status["run_id"], "run-1")
            self.assertEqual(status["phase"], "incomplete")
            self.assertFalse((run / "bundle.json").exists())
            with self.assertRaisesRegex(ValueError, "reuse"):
                history_device.prepare_coordinator(run, allocation)

    def test_bootstrap_joins_installed_build_and_retains_failures_without_device_actions(self):
        real_capture = history_device.capture_module()
        reader = real_capture.device_reader()
        listing = json.loads((SCRIPT.parent / "fixtures/history-device/device-list.json").read_text())
        selected_device = reader.resolve(listing, "M5")
        import copy
        online_listing = copy.deepcopy(listing)
        online = online_listing["result"]["devices"][0]
        online["properties"]["connection"]["state"] = "connected"
        online["connectionProperties"]["tunnelState"] = "connected"
        online["deviceProperties"]["ddiServicesAvailable"] = True
        class FakeCapture:
            CaptureError = real_capture.CaptureError
            def __init__(self, bad):
                self.bad = bad
                self.calls = []
            def literal_argv(self, prefix, command): return prefix + command
            def device_reader(self): return reader
            def run_literal(self, prefix, command, receipt):
                self.calls.append(("probe", command))
                Path(receipt).write_text(json.dumps({"argv":command,"exit_code":0}))
                if self.bad == "exists" and "lexists" in " ".join(command):
                    raise self.CaptureError("device output path already exists")
                if "xctrace" in command:
                    section = "Devices Offline" if self.bad == "offline" else "Devices"
                    return f"== {section} ==\nM5 ({selected_device['udid']})\n"
                return ""
            def check_listed_readiness(self, device, output):
                return real_capture.check_listed_readiness(device, output)
            def verify_literal_prefix(self, prefix, receipt):
                self.calls.append(("prefix", prefix))
                Path(receipt).write_text("{}")
            def collect_core_status(self, run, phase, command, hello):
                self.calls.append(("core", command))
                return {"identity":{"core_id":"core-1", "pid":7}}
            def collect_host_config(self, run, prefix, pid, *, phase):
                return {"pid":pid, "history_mb":50.0, "effective":True}
            def pull_text(self, run, source, destination, machine, prefix):
                self.calls.append(("pull", str(source)))
                name = str(source).removeprefix("/checkout/target/history-runs/run-1/")
                app = "/checkout/target/history-runs/run-1/target/aarch64-apple-ios/release/yebisu.app"
                signed = {"app":app, "bundle_id":"com.shin1ohno.yebisu", "target":"aarch64-apple-ios",
                          "app_sha":"a" * 40, "fork_revision":"b" * 40,
                          "executable_sha256":"c" * 64, "plist_sha256":"d" * 64,
                          "macho_uuid":"AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE"}
                if self.bad == "sha": signed["app_sha"] = "e" * 40
                if self.bad == "uuid": signed["macho_uuid"] = "missing"
                install_argv = ["xcrun", "devicectl", "device", "install", "app", "--device", selected_device["identifier"],
                                app, "--json-output", "/checkout/target/history-runs/run-1/install.json"]
                if self.bad == "install": install_argv[6] = "other-device"
                selected = dict(selected_device)
                if self.bad == "device": selected["udid"] = "wrong-udid"
                fresh = copy.deepcopy(online_listing)
                if self.bad == "ddi": fresh["result"]["devices"][0]["deviceProperties"]["ddiServicesAvailable"] = False
                data = {"devices.json":listing, "preflight-devices.json":fresh,
                        "device-selection.json":{"complete":True,"device":selected},
                        "build/build-signed.json":signed, "build-status.json":{"complete":True,"app":app,
                                                                           "app_sha":signed["app_sha"],"fork_revision":signed["fork_revision"]},
                        "install.json":{"error":None,"info":{"outcome":"success"},"result":{"launchServicesIdentifier":"app-id"}},
                        "install-status.json":{"complete":True,"exit_code":0,"argv":install_argv}}[name]
                destination = Path(destination); destination.parent.mkdir(parents=True, exist_ok=True)
                destination.write_text(json.dumps(data))
            def inventory_binary_directory(self, run, app, label, prefix):
                binary = "f" * 64 if self.bad == "binary" else "c" * 64
                return {"files":[{"path":"yebisu","sha256":binary},{"path":"Info.plist","sha256":"d" * 64}]}
        for bad in (None, "sha", "install", "binary", "uuid", "device", "offline", "ddi", "exists"):
            with self.subTest(bad=bad), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "run-1"
                allocation = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned", "device":"M5",
                              "host_run_dir":str(run), "device_run_dir":"/checkout/target/history-runs/run-1",
                              "expected_app_sha":"a" * 40, "expected_fork_sha":"b" * 40, "recorder_time_limit":7200, "post_gate_reserve":600,
                              "host_exec_prefix":[], "device_exec_prefix":["hc", "exec", "--on", "mini", "--"],
                              "device_machine":"mini", "device_run_prefix":["hc", "run", "--json", "--bg", "--no-parent", "--no-notify", "--on", "mini", "--"],
                              "device_read_prefix":["hc", "read"], "device_kill_prefix":["hc", "kill"], "device_status_prefix":["hc", "get", "--json"], "device_remove_prefix":["hc", "rm", "--json"]}
                fake = FakeCapture(bad)
                history_device.prepare_coordinator(run, allocation, fake)
                with mock.patch.object(history_device._runtime, "allocated_core_status", return_value={"identity":{"core_id":"core-1", "pid":7}}):
                    if bad is None:
                        result = history_device.bootstrap_preflight(run, allocation, fake)
                        self.assertTrue(result["complete"])
                        self.assertEqual(len([call for call in fake.calls if call[0] == "pull"]), 7)
                        self.assertIn("calibration samples are pending", history_device.status(run)["failure"])
                    else:
                        with self.assertRaises(ValueError):
                            history_device.bootstrap_preflight(run, allocation, fake)
                        self.assertFalse(json.loads((run / "bootstrap-status.json").read_text())["complete"])
                        self.assertTrue(history_device.status(run)["failure"])
                self.assertFalse((run / "bundle.json").exists())

    def test_device_preflight_retains_uncalibrated_state_and_never_retries(self):
        class FakeCapture:
            class CaptureError(Exception):
                pass
            def __init__(self, fail=False): self.fail = fail; self.calls = []
            def launch_app(self, run, device, manifest):
                self.calls.append(("launch", device, manifest["run_id"]))
                return {"pid":42, "pid_verified":False}
            def collect_preflight(self, run, device, run_id, pid):
                self.calls.append(("preflight", device, run_id, pid))
                if self.fail: raise self.CaptureError("device copy failed")
                return {"probes_complete":True, "process_format_verified":False, "crash_format_verified":False}
        for fail in (False, True):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "target/history-runs/run-1"
                run.mkdir(parents=True, mode=0o700)
                manifest = {"run_id":"run-1", "host":"pro-dev", "core_session":"owned",
                            "fixture_script":"/owned/run-1/history-fixture.py", "case":"primary",
                            "panes":4, "columns":200, "emitted_rows":60000, "fixture_timeout":7860}
                fake = FakeCapture(fail)
                for bad in (dict(manifest, fixture_script="/owned/../bad"), dict(manifest, panes=True),
                            dict(manifest, case="matrix"), dict(manifest, host="bad\nname")):
                    with self.assertRaises(ValueError):
                        history_device.device_calibration_preflight(run, "device-id", bad, fake)
                with self.assertRaises(ValueError):
                    history_device.device_calibration_preflight(run, "", manifest, fake)
                self.assertEqual(fake.calls, [])
                if fail:
                    with self.assertRaisesRegex(ValueError, "device copy failed"):
                        history_device.device_calibration_preflight(run, "device-id", manifest, fake)
                else:
                    result = history_device.device_calibration_preflight(run, "device-id", manifest, fake)
                    self.assertTrue(result["capture_complete"])
                    self.assertFalse(result["calibrated"])
                receipt = json.loads((run / "device-preflight-status.json").read_text())
                self.assertFalse(receipt["calibrated"])
                self.assertEqual(len(fake.calls), 2)
                with self.assertRaisesRegex(ValueError, "reuse"):
                    history_device.device_calibration_preflight(run, "device-id", manifest, fake)
                self.assertEqual(len(fake.calls), 2)

    def test_named_run_is_owned_and_never_reused(self):
        with tempfile.TemporaryDirectory() as root:
            run = history_device.new_run(Path(root), "run-1")
            self.assertEqual(run, Path(root) / "run-1")
            with self.assertRaises(FileExistsError):
                history_device.new_run(Path(root), "run-1")
            with self.assertRaisesRegex(ValueError, "identifier"):
                history_device.new_run(Path(root), "../escape")

    def test_device_side_run_directory_is_git_ignored(self):
        repository = SCRIPT.resolve().parents[2]
        result = subprocess.run(["git", "-C", str(repository), "check-ignore", "-q",
                                 "target/history-runs/example/install.json"], timeout=10)
        self.assertEqual(result.returncode, 0)

    def test_install_handoff_stops_and_keeps_failed_status(self):
        calls = []
        class FakeCapture:
            class CaptureError(Exception):
                pass
            @staticmethod
            def select_device(_run, wanted):
                calls.append(("select", wanted))
                return {"identifier": "physical-id"}
            @staticmethod
            def build_app(_run, _source, team):
                calls.append(("build", team))
                return {"app": "/owned/yebisu.app", "app_sha": "a" * 40}
            @staticmethod
            def install_app(_run, device, _app):
                calls.append(("install", device))
                raise FakeCapture.CaptureError("CoreDevice error 3002")
        with tempfile.TemporaryDirectory() as root:
            run, result = history_device.owner_install(Path(root), "M5", "TEAMID1234", FakeCapture)
            self.assertEqual(calls, [("select", "M5"), ("build", "TEAMID1234"), ("install", "physical-id")])
            self.assertEqual(result["phase"], "failed")
            self.assertIn("3002", result["failure"])
            self.assertEqual(history_device.status(run)["owner_action"], "rerun the install step")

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
            displayed = json.loads(result.stdout)
            self.assertEqual(displayed["returns"], 0)
            self.assertTrue(any("20 away and 20 back" in item for item in displayed["required_owner_actions"]))
            self.assertTrue(any("other five" in item for item in displayed["required_owner_actions"]))
            self.assertIn("device_machine and device execution prefix", displayed["controller_allocation_inputs"])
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

    def test_status_names_uncalibrated_samples_and_synthetic_files_do_not_enable_gate(self):
        with tempfile.TemporaryDirectory() as root:
            run = history_device.new_run(Path(root), "sample-run")
            rows = history_device.status(run)["calibration_samples"]
            self.assertEqual({row["sample"] for row in rows}, {
                "Activity Monitor memory export", "device process listing",
                "systemCrashLogs inventory", "device crash report", "xctrace start notification",
            })
            self.assertTrue(all(row["state"] == "missing" for row in rows))
            for row in rows:
                content = json.dumps({"ready":True,"physical_ready":False,"notification":{"synthetic":True}}) if row["sample"] == "xctrace start notification" else "synthetic fixture, not device evidence"
                (run / row["file"]).write_text(content)
            rows = history_device.status(run)["calibration_samples"]
            self.assertTrue(all(row["state"] == "file present, parser uncalibrated" for row in rows))
            result = subprocess.run([sys.executable, "-I", "-B", str(SCRIPT), "run", "--run-dir", str(run)],
                                    capture_output=True, text=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse((run / "bundle.json").exists())

    def test_stale_active_receipt_is_visible_after_coordinator_exit(self):
        from datetime import datetime, timedelta, timezone
        with tempfile.TemporaryDirectory() as root:
            run = history_device.new_run(Path(root), "stale-run")
            data = json.loads((run / "run-status.json").read_text())
            data.update(phase="filling", updated_at=(datetime.now(timezone.utc) - timedelta(seconds=121)).isoformat())
            history_device.atomic_json(run / "run-status.json", data)
            status = history_device.status(run)
            self.assertTrue(status["stale"])
            self.assertIn("stale", status["stale_detail"])
            self.assertIsNone(status["failure"])
            data["phase"] = "failed"
            data["failure"] = "retained failure"
            history_device.atomic_json(run / "run-status.json", data)
            status = history_device.status(run)
            self.assertFalse(status["stale"])
            self.assertEqual(status["failure"], "retained failure")

    def test_matrix_join_checks_every_pane_without_claiming_physical_result(self):
        coordinator = history_device.coordinator_module()
        manifest = {"run_id":"matrix-1", "host":"owned-host", "core_session":"own", "fixture_script":"/owned/fixture.py",
                    "case":"matrix", "case_id":"matrix-2x120", "panes":2, "columns":120, "emitted_rows":60000, "fixture_timeout":7860}
        records = [{"kind":"fixture-spawned", "run_id":"matrix-1", "sequence":1,
                    "host":"owned-host", "connection_id":3, "terminal_ids":["t1", "t2", "parking"]}]
        fixtures = []
        for index, terminal in enumerate(("t1", "t2"), 2):
            records.append({"kind":"pane-census", "run_id":"matrix-1", "sequence":index, "terminal_id":terminal,
                            "connection_id":3, "epoch":0, "return_index":0, "history_rows":50000, "columns":120, "live_rows":40,
                            "oldest_seen":f"{terminal}:0009960", "newest_seen":f"{terminal}:0059999", "contiguous":True, "duplicates":0})
            fixtures.append({"run_id":"matrix-1", "terminal":terminal, "phase":"idle", "error":None, "emitted":60000,
                             "first":0, "last":59999, "columns":120, "live_rows":40})
        records.extend([{"kind":"interval-complete", "run_id":"matrix-1", "sequence":4, "connection_id":3, "epoch":0, "return_index":0},
                        {"kind":"run-end", "run_id":"matrix-1", "sequence":5, "connection_id":3, "epoch":0, "completed_returns":0}])
        records[3]["panes"] = [{"terminal_id":terminal, "request_id":index, "payload_bytes":100}
                               for index, terminal in enumerate(("t1", "t2"), 1)]
        records[3]["wire"] = {"incomplete":False, "inbound_wire":218, "outbound_wire":0, "other_wire":0,
                              "attempts":[{"terminal_id":terminal, "request_id":index, "channel":index,
                                           "history":10000, "columns":120, "rows":40, "inbound_payload":100,
                                           "inbound_wire":109, "outbound_wire":0, "closed":False, "refused":False}
                                          for index, terminal in enumerate(("t1", "t2"), 1)]}
        wire = history_device.bundle_module().observed_wire_ok
        result = coordinator.matrix_qa_join(manifest, records, fixtures, wire)
        self.assertEqual(len(result["panes"]), 2)
        self.assertEqual((result["physical_result"], result["memory_result"]), ("pending", "pending"))
        import copy
        for mutation in ("missing", "geometry", "wrong-marker", "reconnect", "epoch", "wire"):
            bad = copy.deepcopy(records)
            if mutation == "missing": bad.pop(2)
            elif mutation == "geometry": bad[2]["columns"] = 200
            elif mutation == "wrong-marker": bad[2]["oldest_seen"] = "wrong"
            elif mutation == "reconnect": bad[3]["connection_id"] = 4
            elif mutation == "epoch": bad[2]["epoch"] = 1
            elif mutation == "wire": bad[3]["wire"]["incomplete"] = True
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                coordinator.matrix_qa_join(manifest, bad, fixtures, wire)

    def test_cleanup_uses_names_and_aborts_on_replacement_or_wrong_labels(self):
        coordinator = history_device.coordinator_module()
        manifest = {"run_id":"run-1", "host":"host", "core_session":"own", "fixture_script":"/owned/fixture.py",
                    "case":"matrix", "case_id":"matrix-1x120", "panes":1, "columns":120, "emitted_rows":60000, "fixture_timeout":7860}
        name = "history-run-1-0"
        argv = ["python3", "-I", "-B", "/owned/fixture.py", "run", "--receipt", "/owned/fixture-run-1-0.json",
                "--run-id", "run-1", "--columns", "120", "--rows", "60000", "--timeout", "7860"]
        for case in ("success", "replacement", "label", "argv", "stuck"):
            with self.subTest(case=case):
                calls, live, removed = [], [True], [False]
                def core_probe(): return None
                def cli(args):
                    calls.append(args)
                    if args[0] == "ls":
                        return {"terminals":[] if removed[0] else [{"address":"t1", "name":name}]}
                    if args[0] == "get":
                        return {"address":"t1", "name":name, "state":"live" if live[0] else "finished",
                                "argv":(["bad"] if case == "argv" else argv),
                                "labels":{"yebisu.history.run":"other" if case == "label" else "run-1", "yebisu.history.role":"target"}}
                    if args[0] == "kill":
                        if case == "replacement": raise ValueError("name not found in replacement core")
                        if case != "stuck": live[0] = False
                        return {"state":"finished"}
                    if args[0] == "rm": removed[0] = True; return {"removed":name}
                    raise AssertionError(args)
                if case == "success":
                    self.assertEqual(coordinator.cleanup_owned_fixtures(manifest, core_probe, cli, lambda _:None), [name])
                else:
                    with self.assertRaises(ValueError): coordinator.cleanup_owned_fixtures(manifest, core_probe, cli, lambda _:None)
                for args in calls:
                    if args[0] in ("kill", "rm"): self.assertEqual(args[-1], name)
                if case in ("label", "argv"): self.assertFalse(any(args[0] == "kill" for args in calls))
                if case in ("replacement", "stuck"): self.assertFalse(any(args[0] == "rm" for args in calls))

    def test_cleanup_plan_accepts_only_owned_labelled_spawn_commands(self):
        coordinator = history_device.coordinator_module()
        manifest = {"run_id":"matrix-1", "host":"owned-host", "core_session":"own", "fixture_script":"/owned/fixture.py",
                    "case":"matrix", "case_id":"matrix-1x120", "panes":1, "columns":120, "emitted_rows":60000, "fixture_timeout":7860}
        listing = {"terminals":[{"address":"t1", "name":"history-matrix-1-0"}, {"address":"t2", "name":"history-matrix-1-1"}]}
        details = []
        for index, address in enumerate(("t1", "t2")):
            argv = ["python3", "-I", "-B", "/owned/fixture.py", "run", "--receipt", f"/owned/fixture-matrix-1-{index}.json",
                    "--run-id", "matrix-1", "--columns", "120", "--rows", "60000", "--timeout", "7860"]
            if index == 1: argv.append("--parking")
            details.append({"address":address, "name":f"history-matrix-1-{index}", "state":"live", "argv":argv,
                            "labels":{"yebisu.history.run":"matrix-1", "yebisu.history.role":"parking" if index else "target"}})
        self.assertEqual([row["address"] for row in coordinator.owned_fixture_cleanup_plan(manifest, listing, details)], ["t1", "t2"])
        import copy
        for mutation in ("wrong-run", "wrong-command", "foreign", "duplicate"):
            bad_list, bad_details = copy.deepcopy(listing), copy.deepcopy(details)
            if mutation == "wrong-run": bad_details[0]["labels"]["yebisu.history.run"] = "other"
            elif mutation == "wrong-command": bad_details[0]["argv"][3] = "/other"
            elif mutation == "foreign": bad_list["terminals"][0]["address"] = "other/t1"
            else: bad_list["terminals"][1]["address"] = "t1"
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                coordinator.owned_fixture_cleanup_plan(manifest, bad_list, bad_details)

    def test_reconnect_is_prompted_and_eligible_only_after_same_run_gate_pass(self):
        coordinator = history_device.coordinator_module()
        gate = {"run_id":"run-1", "pid":42, "launch_id":"launch", "validator_exit":0, "crash_complete":True, "accepted":True, "last_sequence":20}
        detach = {"kind":"qa-detach", "run_id":"run-1", "pid":42, "launch_id":"launch", "sequence":21}
        self.assertEqual(coordinator.reconnect_gate_decision("run-1", gate), {"prompt":True, "result":"not run"})
        self.assertEqual(coordinator.reconnect_gate_decision("run-1", gate, detach), {"prompt":False, "result":"eligible"})
        for bad in ({**gate, "validator_exit":1}, {**gate, "crash_complete":False}, {**gate, "run_id":"other"}):
            self.assertEqual(coordinator.reconnect_gate_decision("run-1", bad, detach), {"prompt":False, "result":"not run"})
        for bad in ({**detach, "sequence":20}, {**detach, "run_id":"other"}, {**detach, "pid":43}, {**detach, "launch_id":"other"}):
            self.assertEqual(coordinator.reconnect_gate_decision("run-1", gate, bad), {"prompt":False, "result":"not run"})

    def test_scroll_qa_join_requires_scrolling_and_return_on_same_attachment(self):
        coordinator = history_device.coordinator_module()
        events = [{"kind":"post-gate-scroll", "run_id":"run-1", "terminal_id":"t1", "connection_id":3,
                   "epoch":1, "tab_id":"target", "sequence":index, "history_rows":100, "live_rows":40, "offset":offset}
                  for index, offset in enumerate((0, 8, 20, 0), 1)]
        result = coordinator.scroll_qa_join("run-1", "t1", events, None)
        self.assertEqual(result["physical_result"], "pending")
        self.assertEqual(result["offsets"], [0, 8, 20, 0])
        import copy
        for mutation in ("no-scroll", "no-bottom", "connection", "sequence"):
            bad = copy.deepcopy(events)
            if mutation == "no-scroll": bad[1]["offset"] = bad[2]["offset"] = 0
            elif mutation == "no-bottom": bad[-1]["offset"] = 5
            elif mutation == "connection": bad[2]["connection_id"] = 4
            else: bad[2]["sequence"] = bad[1]["sequence"]
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                coordinator.scroll_qa_join("run-1", "t1", bad, True)

    def test_input_qa_join_requires_owned_ordered_bursts_and_physical_acknowledgement(self):
        coordinator = history_device.coordinator_module()
        spawned = {"kind":"fixture-spawned", "run_id":"run-1", "terminal_ids":["t1", "parking"]}
        burst = {"bytes":3, "sha256":"a" * 64, "non_ascii":True}
        fixture = {"run_id":"run-1", "terminal":"t1", "phase":"input-observed", "error":None,
                   "emitted":60000, "input_observations":[burst, {**burst, "non_ascii":False}]}
        confirmed = {"japanese":True, "hardware_keyboard":None, "candidate_cursor":False}
        result = coordinator.input_qa_join("run-1", spawned, fixture, confirmed)
        self.assertEqual(result["physical_results"], {"japanese":"pass", "hardware_keyboard":"pending", "candidate_cursor":"fail"})
        for bad in ({**fixture, "terminal":"parking"}, {**fixture, "run_id":"other"}, {**fixture, "phase":"failed", "error":"timeout"},
                    {**fixture, "input_observations":[{**burst, "non_ascii":False}, burst]},
                    {**fixture, "input_observations":[burst]}):
            with self.assertRaises(ValueError):
                coordinator.input_qa_join("run-1", spawned, bad, confirmed)
        with self.assertRaises(ValueError):
            coordinator.input_qa_join("run-1", spawned, fixture, {**confirmed, "japanese": 1})

    def test_fixture_cleanup_failure_is_visible_after_coordinator_exit(self):
        with tempfile.TemporaryDirectory() as root:
            run = history_device.new_run(Path(root), "cleanup-run")
            history_device.atomic_json(run / "fixture-cleanup-cleanup-run.json", {"complete":False, "error":"owned fixture still live"})
            state = history_device.status(run)
            self.assertEqual(state["phase"], "incomplete")
            self.assertEqual(state["failure"], "owned fixture still live")

    def test_recorder_start_without_end_is_visible_and_stale(self):
        with tempfile.TemporaryDirectory() as root:
            run = history_device.new_run(Path(root), "recorder-stale")
            path = run / "main-recorder-start.json"
            history_device.atomic_json(path, {"pid": 123, "address": "mini/t1", "error": None})
            now = time.time()
            os.utime(path, (now - 121, now - 121))
            state = history_device.status(run)
            self.assertTrue(state["stale"])
            self.assertEqual(state["recorder"]["state"], "end-receipt-missing")
            self.assertEqual(state["recorder"]["address"], "mini/t1")
            self.assertIn("no end receipt", state["stale_detail"])

    def test_missing_status_is_not_reported_as_success(self):
        with tempfile.TemporaryDirectory() as root:
            result = subprocess.run([sys.executable, "-I", "-B", str(SCRIPT), "status",
                                     "--run-dir", root], capture_output=True, text=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("status is missing", result.stderr)

    def test_install_entrypoint_hands_off_to_owned_installer(self):
        from contextlib import redirect_stdout
        from io import StringIO
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "run-1"
            with patch.object(history_device, "owner_install", return_value=(run, {"phase":"installed", "failure":None})) as install:
                output = StringIO()
                with redirect_stdout(output):
                    result = history_device.main(["install", "--root", root, "--run-id", "run-1", "--team", "TEAMID1234"])
                self.assertEqual(result, 0)
                self.assertEqual(output.getvalue().strip(), str(run))
                install.assert_called_once_with(Path(root), "M5", "TEAMID1234", run_id="run-1")
