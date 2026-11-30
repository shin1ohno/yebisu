"""Post-gate orchestration tests use synthetic evidence only."""

import json
from pathlib import Path
import tempfile
import unittest

import history_device_postgate as postgate
import history_device_qa as qa
import history_device_runtime as runtime


class MatrixConnectTests(unittest.TestCase):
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

