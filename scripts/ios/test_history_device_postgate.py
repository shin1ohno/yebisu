"""Post-gate orchestration tests use synthetic evidence only."""

import json
from pathlib import Path
import tempfile
import unittest

import history_device_postgate as postgate
import history_device_qa as qa
import history_device_runtime as runtime


class MatrixConnectTests(unittest.TestCase):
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

