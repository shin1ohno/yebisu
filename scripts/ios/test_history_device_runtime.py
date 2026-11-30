"""Runtime adapter tests use synthetic evidence only."""

import json
from pathlib import Path
import tempfile
import unittest


class PrimaryCoordinatorAdapterTests(unittest.TestCase):
    def setUp(self):
        import importlib.util
        spec = importlib.util.spec_from_file_location("history_device_cli_qa", Path(__file__).with_name("history-device.py"))
        self.cli = importlib.util.module_from_spec(spec); spec.loader.exec_module(self.cli)

    def prepare(self, root):
        from datetime import datetime, timezone
        run = Path(root); (run / "device-evidence").mkdir()
        values = {"manifest.json":{}, "bootstrap-status.json":{"complete":True,"device":{"identifier":"device-id","udid":"udid"}},
                  "device-evidence/launch-status.json":{"complete":True,"pid":42},
                  "device-evidence/process-identity.json":{"calibrated":True,"pid":42},
                  "device-evidence/calibration-status.json":{"mapping_verified":True,"pid":42},
                  "run-status.json":{"phase":"calibrating","updated_at":datetime.now(timezone.utc).isoformat(),
                                     "pane_counts":[],"returns":0,"owner_action":"wait","failure":None}}
        for name, value in values.items(): (run / name).write_text(json.dumps(value))
        return run

    def test_unready_notification_never_prompts_or_starts_fixture(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = self.prepare(root); capture_adapter = mock.Mock(); coordinator = mock.Mock(); recorder = mock.Mock()
            recorder.start_listener.return_value = {"owned":"listener"}
            recorder.start_main_trace.return_value = ({"pid":7}, object())
            recorder.wait_trace_ready.return_value = {"ready":False,"calibrated":False,"physical_ready":False,"error":"notification timeout"}
            allocation = {"run_id":run.name}
            with mock.patch.object(self.cli._runtime, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli._runtime, "cleanup_fixtures") as cleanup:
                with self.assertRaisesRegex(ValueError, "notification timeout"):
                    self.cli.run_prepared_primary(run, capture=capture_adapter, coordinator=coordinator, recorder=recorder)
            coordinator.collect_owned_process_sample.assert_not_called()
            coordinator.prepare_connect_prompt.assert_not_called()
            cleanup.assert_not_called()
            self.assertEqual(json.loads((run / "run-status.json").read_text())["phase"], "incomplete")

    def test_uncalibrated_process_sample_fails_before_connect_prompt(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = self.prepare(root); capture_adapter = mock.Mock(); coordinator = mock.Mock(); recorder = mock.Mock()
            recorder.start_listener.return_value = {"owned":"listener"}
            recorder.start_main_trace.return_value = ({"pid":7}, object())
            recorder.wait_trace_ready.return_value = {"ready":True,"calibrated":True,"physical_ready":True}
            coordinator.collect_owned_process_sample.return_value = {"calibrated":False,"running":None}
            coordinator.probe_gate_recorder.return_value = {"recorder_live":True}
            coordinator.prepare_connect_prompt.side_effect = AssertionError("unexpected connect prompt")
            (run / "core-status-preflight-receipt.json").write_text(json.dumps({"identity":{}}))
            allocation = {"run_id":run.name, "expected_host_core":{}}
            with mock.patch.object(self.cli._runtime, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli._runtime, "allocated_core_status") as core:
                with self.assertRaisesRegex(ValueError, "process monitor is uncalibrated"):
                    self.cli.run_prepared_primary(run, capture=capture_adapter, coordinator=coordinator, recorder=recorder)
            core.assert_not_called(); coordinator.prepare_connect_prompt.assert_not_called()
            self.assertEqual(json.loads((run / "run-status.json").read_text())["phase"], "incomplete")

    def test_synthetic_coordinator_uses_ordered_callbacks_and_fails_closed_after_collection(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = self.prepare(root); capture_adapter = mock.Mock(); coordinator = mock.Mock(); recorder = mock.Mock()
            recorder.start_listener.return_value = {"owned":"listener"}
            recorder.start_main_trace.return_value = ({"pid":7}, object())
            recorder.wait_trace_ready.return_value = {"ready":True,"calibrated":True,"physical_ready":True}
            coordinator.collect_owned_process_sample.return_value = {"calibrated":True,"pid":42,"running":True}
            coordinator.probe_gate_recorder.return_value = {"recorder_live":True}
            coordinator.read_host_fixtures.return_value = []
            coordinator.advance_fixture_fill.return_value = "waiting-fixtures"
            state = json.loads((run / "run-status.json").read_text())
            coordinator.gate_owner_status.return_value = {**state,"phase":"filling"}
            first = {"identity":{"core_id":"core", "pid":10,"holder_instance":"holder"}, "monotonic_start_ms":100}
            before = {"identity":first["identity"], "monotonic_start_ms":120}
            (run / "core-status-preflight-receipt.json").write_text(json.dumps(first))
            (run / "device-evidence/build").mkdir()
            (run / "device-evidence/build/build-signed.json").write_text("{}")
            allocation = {"run_id":run.name,"expected_host_core":first["identity"],"host_exec_prefix":[],"recorder_time_limit":30}
            def drive(_run, _run_id, _pid, _limit, snapshot, process_check, advance, *_args, **_kwargs):
                self.assertTrue(process_check(1)["running"])
                self.assertTrue(snapshot(1)["complete"])
                self.assertEqual(advance([{"kind":"fixture-spawned"}]), "waiting-fixtures")
                return {"complete":True,"physical_accepted":False,"last_sequence":10}
            coordinator.drive_primary_snapshots.side_effect = drive
            qa_adapter = mock.Mock()
            postgate = mock.Mock(); postgate.prepare_primary_evidence.return_value = ({"source":"synthetic"},{"source":"synthetic"})
            spec = mock.Mock()
            with mock.patch.object(self.cli._runtime, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli._runtime, "allocated_core_status", return_value=before) as core, \
                 mock.patch.object(self.cli._runtime, "app_manifest", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli._runtime, "coordinate_snapshot", return_value={"complete":True}), \
                 mock.patch.object(self.cli._runtime, "qa_module", return_value=qa_adapter), \
                 mock.patch.object(self.cli._runtime, "bundle_module", return_value=mock.Mock()), \
                 mock.patch.object(self.cli._runtime.importlib.util, "spec_from_file_location", return_value=spec), \
                 mock.patch.object(self.cli._runtime.importlib.util, "module_from_spec", return_value=postgate), \
                 mock.patch.object(self.cli._runtime, "status", side_effect=lambda path:json.loads((Path(path) / "run-status.json").read_text())), \
                 mock.patch.object(self.cli._runtime, "cleanup_fixtures") as cleanup:
                with self.assertRaisesRegex(ValueError, "adapters are uncalibrated"):
                    self.cli.run_prepared_primary(run, capture=capture_adapter, coordinator=coordinator, recorder=recorder)
            self.assertIsNone(core.call_args.args[3])
            coordinator.prepare_connect_prompt.assert_called_once()
            self.assertEqual(coordinator.collect_owned_crash_inventory.call_count, 2)
            qa_adapter.finalize_primary_evidence.assert_called_once()
            cleanup.assert_called_once()
            self.assertEqual(json.loads((run / "run-status.json").read_text())["phase"], "incomplete")
            self.assertFalse((run / "gate-pass.json").exists())

    def test_recorder_start_failure_reaps_only_its_owned_listener(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = self.prepare(root); capture_adapter = mock.Mock(); coordinator = mock.Mock(); recorder = mock.Mock()
            owner = mock.Mock(); owner.poll.return_value = None
            listener = {"process":owner,"registration":{"supervisor_pid":17,"listener_pid":18}}
            recorder.start_listener.return_value = listener
            recorder.start_main_trace.side_effect = ValueError("start failed")
            recorder.listener_owned.return_value = True
            with mock.patch.object(self.cli._runtime, "validate_allocation", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli._runtime, "cleanup_fixtures") as cleanup:
                with self.assertRaisesRegex(ValueError, "start failed"):
                    self.cli.run_prepared_primary(run, capture=capture_adapter, coordinator=coordinator, recorder=recorder)
            recorder.stop_listener.assert_called_once_with(listener)
            recorder.verify_listener_stopped.assert_called_once()
            recorder.wait_main_trace.assert_not_called()
            cleanup.assert_not_called()

    def test_verified_gate_dispatches_to_postgate_adapter(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = self.prepare(root); capture = mock.Mock(); coordinator = mock.Mock(); recorder = mock.Mock()
            recorder.start_listener.return_value = {"owned":"listener"}
            recorder.start_main_trace.return_value = ({"pid":7}, object())
            recorder.wait_trace_ready.return_value = {"ready":True,"calibrated":True,"physical_ready":True}
            coordinator.collect_owned_process_sample.return_value = {"calibrated":True,"pid":42,"running":True}
            coordinator.probe_gate_recorder.return_value = {"recorder_live":True}
            coordinator.gate_owner_status.return_value = json.loads((run / "run-status.json").read_text())
            coordinator.drive_primary_snapshots.return_value = {"complete":True,"last_sequence":10}
            first = {"identity":{"core_id":"core","pid":10,"holder_instance":"holder"},"monotonic_start_ms":100}
            before = {"identity":first["identity"],"monotonic_start_ms":120}
            (run / "core-status-preflight-receipt.json").write_text(json.dumps(first))
            (run / "device-evidence/build").mkdir(); (run / "device-evidence/build/build-signed.json").write_text("{}")
            allocation = {"run_id":run.name,"expected_host_core":first["identity"],"host_exec_prefix":[],"recorder_time_limit":30}
            qa_adapter = mock.Mock(); qa_adapter.finalize_primary_evidence.return_value = {"gate":{"accepted":True}}
            postgate = mock.Mock(); postgate.prepare_primary_evidence.return_value = ({"source":"synthetic"},{"source":"synthetic"})
            postgate.run_verified_primary.return_value = {"state":"synthetic-review"}
            spec = mock.Mock()
            with mock.patch.object(self.cli._runtime, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli._runtime, "allocated_core_status", return_value=before), \
                 mock.patch.object(self.cli._runtime, "app_manifest", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli._runtime, "qa_module", return_value=qa_adapter), \
                 mock.patch.object(self.cli._runtime, "bundle_module", return_value=mock.Mock()), \
                 mock.patch.object(self.cli._runtime.importlib.util, "spec_from_file_location", return_value=spec), \
                 mock.patch.object(self.cli._runtime.importlib.util, "module_from_spec", return_value=postgate):
                result = self.cli.run_prepared_primary(run, capture=capture, coordinator=coordinator, recorder=recorder)
            self.assertEqual(result["state"], "synthetic-review")
            self.assertEqual(postgate.run_verified_primary.call_args.args[1:5], (allocation,"device-id","udid",42))

    def test_incomplete_snapshot_loop_never_starts_trace_inspection(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = self.prepare(root); adapter = mock.Mock(); coordinator = mock.Mock(); recorder = mock.Mock()
            recorder.start_listener.return_value = {"owned":"listener"}
            recorder.start_main_trace.return_value = ({"pid":7}, object())
            recorder.wait_trace_ready.return_value = {"ready":True,"calibrated":True,"physical_ready":True}
            coordinator.collect_owned_process_sample.return_value = {"calibrated":True,"pid":42,"running":True}
            coordinator.probe_gate_recorder.return_value = {"recorder_live":True}
            coordinator.gate_owner_status.return_value = json.loads((run / "run-status.json").read_text())
            coordinator.drive_primary_snapshots.return_value = {"complete":False}
            first = {"identity":{"core_id":"core","pid":10,"holder_instance":"holder"},"monotonic_start_ms":100}
            before = {"identity":first["identity"],"monotonic_start_ms":120}
            (run / "core-status-preflight-receipt.json").write_text(json.dumps(first))
            allocation = {"run_id":run.name,"expected_host_core":first["identity"],"host_exec_prefix":[],"recorder_time_limit":30}
            with mock.patch.object(self.cli._runtime, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli._runtime, "allocated_core_status", return_value=before), \
                 mock.patch.object(self.cli._runtime, "app_manifest", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli._runtime, "cleanup_fixtures") as cleanup:
                with self.assertRaisesRegex(ValueError, "primary collection is incomplete"):
                    self.cli.run_prepared_primary(run, capture=adapter, coordinator=coordinator, recorder=recorder)
            recorder.wait_main_trace.assert_not_called()
            coordinator.collect_owned_crash_inventory.assert_not_called()
            cleanup.assert_called_once()

    def test_final_process_loss_blocks_crash_collection(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = self.prepare(root); adapter = mock.Mock(); coordinator = mock.Mock(); recorder = mock.Mock()
            recorder.start_listener.return_value = {"owned":"listener"}
            recorder.start_main_trace.return_value = ({"pid":7}, object())
            recorder.wait_trace_ready.return_value = {"ready":True,"calibrated":True,"physical_ready":True}
            coordinator.collect_owned_process_sample.side_effect = [{"calibrated":True,"pid":42,"running":True},
                                                                    {"calibrated":True,"pid":42,"running":False}]
            coordinator.probe_gate_recorder.return_value = {"recorder_live":True}
            coordinator.gate_owner_status.return_value = json.loads((run / "run-status.json").read_text())
            coordinator.drive_primary_snapshots.return_value = {"complete":True,"physical_accepted":False}
            first = {"identity":{"core_id":"core","pid":10,"holder_instance":"holder"},"monotonic_start_ms":100}
            before = {"identity":first["identity"],"monotonic_start_ms":120}
            (run / "core-status-preflight-receipt.json").write_text(json.dumps(first))
            allocation = {"run_id":run.name,"expected_host_core":first["identity"],"host_exec_prefix":[],"recorder_time_limit":30}
            with mock.patch.object(self.cli._runtime, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli._runtime, "allocated_core_status", return_value=before), \
                 mock.patch.object(self.cli._runtime, "app_manifest", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli._runtime, "cleanup_fixtures") as cleanup:
                with self.assertRaisesRegex(ValueError, "final owned app process is not verified live"):
                    self.cli.run_prepared_primary(run, capture=adapter, coordinator=coordinator, recorder=recorder)
            coordinator.collect_owned_crash_inventory.assert_not_called()
            cleanup.assert_called_once()


