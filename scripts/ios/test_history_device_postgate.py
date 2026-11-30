"""Post-gate orchestration tests use synthetic evidence only."""

import json
from pathlib import Path
import tempfile
import unittest

import history_device_postgate as postgate
import history_device_qa as qa
import history_device_runtime as runtime


class MatrixConnectTests(unittest.TestCase):
    def test_remote_termination_checks_expected_pid_before_calling_capture(self):
        import subprocess
        import sys
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); (run / "launch-status.json").write_text(json.dumps({"pid":42,"complete":True}))
            marker = run / "called"; module = run / "capture.py"
            module.write_text("from pathlib import Path\ndef validate_calibrated_process_exit(*args): return {}\n"
                              "def terminate_after_inspection(run, device, exit_validator=None):\n"
                              " Path(run, 'called').write_text(device)\n return {'complete': True}\n")
            command = [sys.executable,"-I","-B","-c",postgate.REMOTE_TERMINATE,str(module),str(run),"device"]
            denied = subprocess.run([*command,"43"], capture_output=True, text=True, timeout=10, check=False)
            self.assertNotEqual(denied.returncode, 0); self.assertFalse(marker.exists())
            accepted = subprocess.run([*command,"42"], capture_output=True, text=True, timeout=10, check=False)
            self.assertEqual(accepted.returncode, 0, accepted.stderr); self.assertEqual(marker.read_text(), "device")

    def test_inspection_adapter_runs_on_device_and_pulls_before_termination(self):
        import hashlib
        from unittest import mock
        for case in ("injected", "missing", "default", "nogate"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root); expected = {"run_id":run.name,"pid":42,"device":"device","end_sequence":99}
                gate = {"run_id":run.name,"source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,
                        "pid":42,"launch_id":"launch","last_sequence":99}
                if case != "nogate": qa._qa_write_once(run / "gate-pass.json", gate)
                remote = Path("/checkout/target/history-runs") / run.name
                paths = {key:remote / f"{key}.txt" for key in ("trace","process","crashes")}
                blobs = {key:key.encode() for key in paths}
                receipt = {**expected,"source":"physical","trace_complete":True,"process_complete":True,"crash_complete":True,
                           "artifacts":{key:hashlib.sha256(value).hexdigest() for key,value in blobs.items()}}
                status = {"run_id":run.name,"source":"physical","complete":True,"error":None,"receipt":str(remote / "primary-inspection.json")}
                ended = {"pid":42,"device":"device","reason":"post-inspection case transition","complete":True,"exit_observed":True}
                calls = []
                class FakeCapture:
                    CaptureError = ValueError
                    def run_literal(self, prefix, argv, destination, **kwargs):
                        calls.append(("run", prefix, argv)); return json.dumps(status if "device-inspection" in argv else ended)
                    def pull_text(self, _run, source, target, machine, prefix):
                        calls.append(("pull", str(source)))
                        if case == "missing" and Path(source).name == "process.txt": raise ValueError("missing process artifact")
                        if Path(source).name == "device-inspection-status.json": data = json.dumps(status).encode()
                        elif Path(source).name == "primary-inspection.json": data = json.dumps(receipt).encode()
                        elif Path(source).name == "planned-end.json": data = json.dumps(ended).encode()
                        elif Path(source).name == "processes-after-planned-end.json": data = b"{}"
                        else: data = blobs[Path(source).stem]
                        target.write_bytes(data); target.chmod(0o600)
                terminate = mock.Mock(return_value=ended)
                allocation = {"device_machine":"mini","device_exec_prefix":["hc","exec","--on","mini","--"]}
                with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
                    outcome = postgate.inspect_and_terminate(run, allocation, expected, remote, paths, None if case == "default" else terminate,
                        qa=qa, capture=FakeCapture(), write_status=runtime.atomic_json)
                self.assertEqual(outcome["complete"], case in ("injected", "default"))
                self.assertEqual(terminate.call_count, 1 if case == "injected" else 0)
                self.assertEqual(calls[0][0], "run"); self.assertIn("device-inspection", calls[0][2])
                if case == "nogate": self.assertTrue((run / "device-inspections" / run.name / "inspection.json").is_file())
                if case == "default":
                    remote_commands = [call for call in calls if call[0] == "run"]
                    self.assertEqual(len(remote_commands), 2)
                    self.assertEqual(remote_commands[1][2][-1], "42")
                else:
                    self.assertTrue(all(call[0] == "pull" for call in calls[1:]))

    def test_device_inspection_cli_fails_before_uncalibrated_capture(self):
        import subprocess
        import sys
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            command = [sys.executable, "-I", "-B", str(Path(__file__).with_name("history-device.py")),
                       "device-inspection", "--run-dir", str(run), "--device", "device"]
            for name in ("trace", "process", "crashes"): command.extend([f"--{name}", str(run / name)])
            result = subprocess.run(command, capture_output=True, text=True, timeout=10, check=False)
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn("uncalibrated", json.loads(result.stdout)["error"])
            self.assertFalse((run / "primary-inspection.json").exists())

    def test_device_inspection_is_local_bound_and_synthetic_is_not_physical(self):
        from unittest import mock
        for case in ("physical-uncalibrated", "synthetic", "changed"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root); qa._qa_write_once(run / "launch-status.json", {"pid":42,"complete":True})
                qa._qa_write_once(run / "process-identity.json", {"pid":42,"device":"device","calibrated":True,
                    "bundle_id":"com.shin1ohno.yebisu", "executable":"yebisu"})
                artifacts = {}
                for name in ("trace", "process", "crashes"):
                    path = run / f"{name}.txt"; path.write_bytes(name.encode()); path.chmod(0o600); artifacts[name] = path
                result = {"run_id":run.name,"pid":42,"device":"device","end_sequence":99,"calibrated":True,
                          "trace_complete":True,"process_complete":True,"crash_complete":True}
                def inspect(_run, _device, _pid, _artifacts):
                    if case == "changed": artifacts["trace"].write_text("changed")
                    return result
                probe = mock.Mock(side_effect=inspect)
                outcome = postgate.inspect_device_evidence(run, "device", artifacts, probe, qa=qa, write_status=runtime.atomic_json,
                    source="physical" if case == "physical-uncalibrated" else "synthetic")
                self.assertEqual(outcome["complete"], case == "synthetic")
                self.assertFalse((run / "primary-inspection.json").exists())
                if case == "physical-uncalibrated": probe.assert_not_called()
                if case == "synthetic":
                    receipt = json.loads((run / "device-inspection-synthetic.json").read_text())
                    self.assertEqual(receipt["source"], "synthetic")
                    self.assertEqual(set(receipt["artifacts"]), {"trace","process","crashes"})

    def test_termination_requires_both_gate_and_matching_device_artifacts(self):
        import hashlib
        from unittest import mock
        for case in ("missing", "run", "digest", "gate", "both"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root); expected = {"run_id":run.name,"pid":42,"device":"device","end_sequence":99}
                gate = {"run_id":run.name,"source":"physical","accepted":case != "gate","validator_exit":0,"crash_complete":True,
                        "pid":42,"launch_id":"launch","last_sequence":99}
                qa._qa_write_once(run / "gate-pass.json", gate)
                artifacts, hashes = {}, {}
                for name in ("trace", "process", "crashes"):
                    path = run / f"{name}.txt"; path.write_bytes(name.encode()); path.chmod(0o600)
                    artifacts[name] = path; hashes[name] = hashlib.sha256(name.encode()).hexdigest()
                receipt = {**expected,"source":"physical","trace_complete":True,"process_complete":True,"crash_complete":True,"artifacts":hashes}
                if case == "run": receipt["run_id"] = "other"
                if case == "digest": receipt["artifacts"]["trace"] = "0" * 64
                path = run / "device-inspection.json"
                if case != "missing": qa._qa_write_once(path, receipt)
                terminated = {"pid":42,"device":"device","reason":"post-inspection case transition","complete":True,"exit_observed":True}
                terminate = mock.Mock(return_value=terminated)
                with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
                    result = postgate.authorize_termination(run, path, expected, artifacts, terminate, qa=qa, write_status=runtime.atomic_json)
                self.assertEqual(result["complete"], case == "both")
                self.assertEqual(terminate.call_count, 1 if case == "both" else 0)
                if case == "both": terminate.assert_called_once_with(run.name, "device", 42)

    def test_primary_adapter_builds_planner_input_from_owned_receipts(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); gate = {"run_id":run.name,"pid":42,"launch_id":"launch","last_sequence":10}
            qa._qa_write_once(run / "gate-pass.json", gate)
            (run / "device-evidence").mkdir(mode=0o700)
            qa._qa_write_once(run / "device-evidence/launch-status.json", {"pid":42})
            event = {"kind":"post-gate-scroll","terminal_id":"t1","sequence":11,"offset":0}
            evidence = {"run_id":run.name,"pid":42,"launch_id":"launch","calibrated":True,"running":True,
                        "fixture_current":True,"backgrounded":False,"events":[event],"event_cursor":11,
                        "spawned":{"terminal_ids":["t1"]},"fixture":{"terminal":"t1","run_id":run.name}}
            sampler = mock.Mock(return_value=evidence); runtime_adapter = mock.Mock(); cases = mock.Mock(return_value={"cases":[]})
            adapter = postgate.PrimaryAdapter(run, {}, sampler, cases, mock.Mock(), runtime=runtime_adapter,
                qa=qa, coordinator=mock.Mock(), bundle=mock.Mock(), capture=mock.Mock(), runner=mock.Mock())
            with mock.patch.object(qa, "_physical_gate", return_value="physical"):
                state = adapter.read_state()
                cases.return_value = {"cases":[], "primary_end":{"pid":42}}
                self.assertEqual(adapter.read_state()["primary_end"], {"pid":42})
                self.assertEqual(sampler.call_count, 1)
                qa._qa_write_once(run / "scroll-qa.json", {"run_id":run.name})
                with self.assertRaisesRegex(ValueError, "evidence changed"): adapter.read_state()
            self.assertEqual(state["scroll_state"], {"terminal":"t1","events":[event]})
            self.assertEqual(state["launch"], {"pid":42}); self.assertEqual(state["cases"], [])
            sampler.assert_called_once_with("state")
            with mock.patch.object(postgate, "perform_primary_action", return_value={"complete":True}) as action:
                self.assertTrue(adapter.perform("start-japanese-input")["complete"])
            self.assertEqual(action.call_args.args[1], "start-japanese-input")

    def test_primary_sampler_uses_the_owned_fixture_and_host_shaped_inputs(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); gate = {"run_id":run.name,"pid":42,"launch_id":"launch","last_sequence":10}
            qa._qa_write_once(run / "gate-pass.json", gate)
            allocation = {"run_id":run.name,"host_exec_prefix":["literal-host"]}
            namespace = {"expected_host_core":{"core_id":"core"},"host_run_dir":"/owned","host_runtime_dir":"/owned/runtime",
                         "host_state_dir":"/owned/state","host_socket":"/owned/runtime/core.sock","core_session":"space"}
            records = [{"kind":"fixture-spawned","run_id":run.name,"pid":42,"launch_id":"launch","sequence":1,"terminal_ids":["t1"]},
                       {"kind":"post-gate-scroll","run_id":run.name,"terminal_id":"t1","sequence":11,"offset":0}]
            runtime_adapter, capture, coordinator, bundle = (mock.Mock() for _ in range(4))
            runtime_adapter.app_manifest.return_value = {"run_id":run.name}
            bundle.validate_host_namespace.return_value = namespace
            capture.parse_receipt_prefix.return_value = records
            capture.run_literal.side_effect = [json.dumps({"terminals":[{"name":"owned","address":"t1"}]}), json.dumps({"name":"owned"})]
            coordinator.collect_owned_process_sample.return_value = {"calibrated":True,"running":True}
            coordinator.read_host_fixtures.return_value = [{"run_id":run.name,"terminal":"t1"}]
            coordinator.owned_fixture_cleanup_plan.return_value = [{"index":0,"address":"t1","state":"live"}]
            sampler = postgate.PrimarySampler(run, allocation, "device", 42, 4, runtime=runtime_adapter, qa=qa,
                coordinator=coordinator, bundle=bundle, capture=capture, runner=mock.Mock())
            with mock.patch.object(qa, "_physical_gate", return_value="physical"):
                result = sampler("request-scroll-confirmation")
            self.assertTrue(result["fixture_current"]); self.assertEqual(result["event_cursor"], 10)
            self.assertEqual(result["events"], records[1:])
            runtime_adapter.coordinate_snapshot.assert_called_once_with(run, 5, capture)
            self.assertEqual(capture.run_literal.call_args_list[0].args[1][-3:], ["--json", "--label", f"yebisu.history.run={run.name}"])
            self.assertEqual(coordinator.collect_owned_process_sample.call_args.args[4], 7)

    def test_primary_action_passes_host_shaped_evidence_to_owned_control(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); gate = {"run_id":run.name,"pid":42,"launch_id":"launch"}
            qa._qa_write_once(run / "gate-pass.json", gate)
            sample = {"run_id":run.name,"pid":42,"launch_id":"launch","calibrated":True,"running":True,
                      "fixture_current":True,"backgrounded":False,"events":[],"event_cursor":20,
                      "spawned":{"terminal_ids":["target"]},"fixture":{"terminal":"target"}}
            collect = mock.Mock(return_value=sample)
            with mock.patch.object(qa, "_physical_gate", return_value="physical"), \
                 mock.patch.object(qa, "post_gate_fixture_control", return_value={"complete":True}) as control:
                result = postgate.perform_primary_action(run, "start-japanese-input", {"run_id":run.name}, collect,
                    mock.Mock(), mock.Mock(), qa=qa, coordinator=mock.Mock(), bundle=mock.Mock(), capture=mock.Mock())
                self.assertTrue(result["complete"])
                collect.assert_called_once_with("start-japanese-input")
                self.assertEqual(control.call_args.args[4], "japanese")
                self.assertEqual(control.call_args.kwargs["event_cursor"], 20)
                collect.return_value = {**sample, "pid":43}
                with self.assertRaisesRegex(ValueError, "continuity"):
                    postgate.perform_primary_action(run, "start-japanese-input", {}, collect, mock.Mock(), mock.Mock(),
                        qa=qa, coordinator=mock.Mock(), bundle=mock.Mock(), capture=mock.Mock())
                control.assert_called_once()

    def test_confirmation_wait_never_joins_if_owned_process_was_replaced(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); gate = {"run_id":run.name,"pid":42,"launch_id":"launch"}
            qa._qa_write_once(run / "gate-pass.json", gate)
            sample = {"run_id":run.name,"pid":42,"launch_id":"launch","calibrated":True,"running":True,
                      "fixture_current":True,"backgrounded":False,"events":[],"event_cursor":20,
                      "spawned":{},"fixture":{"terminal":"target"}}
            collect = mock.Mock(side_effect=[sample, {**sample,"launch_id":"replacement"}])
            with mock.patch.object(qa, "_physical_gate", return_value="physical"), \
                 mock.patch.object(qa, "create_qa_request", return_value={"nonce":"nonce"}), \
                 mock.patch.object(qa, "wait_qa_response", return_value={"state":"confirmed"}), \
                 mock.patch.object(qa, "record_scroll_qa") as join:
                with self.assertRaisesRegex(ValueError, "continuity"):
                    postgate.perform_primary_action(run, "request-scroll-confirmation", {}, collect, mock.Mock(), mock.Mock(),
                        qa=qa, coordinator=mock.Mock(), bundle=mock.Mock(), capture=mock.Mock())
                join.assert_not_called()

    def test_actual_planner_exposes_scroll_first_then_times_out(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            gate = {"run_id":run.name,"source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,
                    "pid":42,"launch_id":"launch","last_sequence":10}
            qa._qa_write_once(run / "gate-pass.json", gate)
            adapter = mock.Mock(); adapter.read_state.return_value = {"gate":gate,"cases":[]}
            ticks = iter((0, 0, 2))
            with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
                result = postgate.drive_postgate(run, {}, "device", adapter, qa=qa, coordinator=coordinator,
                    validate_allocation=lambda value:value, write_status=runtime.atomic_json,
                    timeout=1, monotonic=lambda:next(ticks), sleep=lambda _:None)
            self.assertEqual(result["state"], "incomplete")
            self.assertEqual(result["reason"], "post-gate run timed out")
            self.assertIn("touch-scroll", adapter.publish.call_args.args[0]["owner_action"])
            adapter.perform.assert_not_called()

    def test_postgate_requires_physical_calibration_before_any_action(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); qa._qa_write_once(run / "gate-pass.json", {"run_id":run.name})
            adapter = mock.Mock()
            result = postgate.drive_postgate(run, {}, "device", adapter, qa=qa, coordinator=mock.Mock(),
                validate_allocation=lambda value:value, write_status=runtime.atomic_json)
            self.assertEqual(result["state"], "incomplete")
            self.assertIn("not verified", result["reason"])
            adapter.read_state.assert_not_called(); adapter.perform.assert_not_called(); adapter.publish.assert_not_called()

    def test_postgate_orders_automatic_actions_once_and_retains_review(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); gate = {"run_id":run.name}; qa._qa_write_once(run / "gate-pass.json", gate)
            adapter = mock.Mock(); adapter.read_state.return_value = {"gate":gate, "cases":[]}
            report = run / "device-qa.md"; report.write_text("synthetic review")
            adapter.finish.return_value = report
            decisions = [{"phase":"physical-qa", "automatic":"start-japanese-input", "owner_action":"wait"},
                         {"phase":"matrix", "automatic":"run-case-1", "owner_action":"wait"},
                         {"phase":"qa-review", "automatic":None, "owner_action":"review"}]
            with mock.patch.object(qa, "_physical_gate", return_value="physical"), \
                 mock.patch.object(qa, "next_post_gate_action", side_effect=decisions):
                result = postgate.drive_postgate(run, {}, "device", adapter, qa=qa, coordinator=mock.Mock(),
                    validate_allocation=lambda value:value, write_status=runtime.atomic_json, sleep=lambda _:None)
            self.assertEqual(result["state"], "review")
            self.assertEqual([call.args[0] for call in adapter.perform.call_args_list], ["start-japanese-input", "run-case-1"])
            self.assertEqual(json.loads((run / "postgate-status.json").read_text()), result)
            with self.assertRaisesRegex(ValueError, "already attempted"):
                postgate.drive_postgate(run, {}, "device", adapter, qa=qa, coordinator=mock.Mock(),
                    validate_allocation=lambda value:value, write_status=runtime.atomic_json)

    def test_postgate_fails_closed_when_action_does_not_advance(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); gate = {"run_id":run.name}; qa._qa_write_once(run / "gate-pass.json", gate)
            adapter = mock.Mock(); adapter.read_state.return_value = {"gate":gate, "cases":[]}
            decision = {"phase":"matrix", "automatic":"run-case-1", "owner_action":"wait"}
            with mock.patch.object(qa, "_physical_gate", return_value="physical"), \
                 mock.patch.object(qa, "next_post_gate_action", return_value=decision):
                result = postgate.drive_postgate(run, {}, "device", adapter, qa=qa, coordinator=mock.Mock(),
                    validate_allocation=lambda value:value, write_status=runtime.atomic_json, sleep=lambda _:None)
            self.assertEqual(result["state"], "incomplete")
            self.assertIn("did not advance", result["reason"])
            adapter.perform.assert_called_once_with("run-case-1")

    def test_matrix_connection_wait_refuses_early_wrong_and_timed_out_requests(self):
        from unittest import mock
        for case in ("accepted", "early", "wrong-host", "wrong-session", "timeout", "uncalibrated"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root); manifest = {"run_id":run.name,"case":"matrix","host":"host","core_session":"space"}
                ready = {key:True for key in ("ready","calibrated","physical_ready","recorder_live")}
                clock = {"calibrated":case != "uncalibrated","offset_ns":0,"uncertainty_ns":100_000_000}
                event = {"kind":"qa-connect-request","run_id":run.name,"host":"host","core_session":"space","time":10.2}
                if case == "wrong-host": event["host"] = "other"
                if case == "wrong-session": event["core_session"] = "other"
                observations = [[event] if case == "early" else [], [] if case == "timeout" else [event]]
                def observe(): return observations.pop(0) if observations else []
                ticks = iter((0, 0, 2)); publish = mock.Mock(); coordinator = mock.Mock()
                coordinator.validate_connect_prompt.return_value = ({"connect_authorized":True}, {})
                result = postgate.wait_matrix_connect(run, manifest, {}, ready, clock, observe, publish,
                    qa=qa, coordinator=coordinator, write_status=runtime.atomic_json, monotonic=lambda:next(ticks), sleep=lambda _:None, wall_ns=lambda:10_000_000_000,
                    timeout_ms=1000)
                self.assertEqual(result["result"], "eligible" if case == "accepted" else "incomplete")
                self.assertEqual(json.loads((run / "matrix-connect-status.json").read_text()), result)
                self.assertEqual(publish.call_count, 0 if case in ("early", "uncalibrated") else 1)
                with self.assertRaisesRegex(ValueError, "already attempted"):
                    postgate.wait_matrix_connect(run, manifest, {}, ready, clock, observe, publish, qa=qa, coordinator=coordinator, write_status=runtime.atomic_json)

