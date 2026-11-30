"""Device QA assembly tests use synthetic data, never physical results."""

import json
from pathlib import Path
import tempfile
import unittest

import history_device_bundle as bundle
import history_device_capture as capture
import history_device_qa as qa
from test_history_device_bundle import synthetic_transcript


class PrimaryGateReceiptTests(unittest.TestCase):
    def test_real_validator_result_does_not_turn_synthetic_input_into_device_pass(self):
        transcript = synthetic_transcript()
        for case in ("synthetic", "forged-physical", "rejected"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "synthetic-run"; run.mkdir()
                candidate = bundle.synthetic_candidate(transcript)
                if case == "rejected": candidate["scenario"]["panes"] = 3
                candidate_path = run / "bundle.synthetic.json"
                candidate_path.write_text(json.dumps(candidate))
                snapshot = run / "history.jsonl"
                snapshot.write_text("".join(json.dumps(row) + "\n" for row in transcript["records"]))
                inspection = {"run_id":"synthetic-run", "pid":42, "end_sequence":len(transcript["records"]),
                              "source":"physical" if case == "forged-physical" else "synthetic",
                              "trace_complete":True,"process_complete":True,"crash_complete":True,"raw_joins_complete":True}
                result = qa.record_primary_gate(run, "synthetic-run", 42, candidate_path, snapshot,
                                                transcript["signed"], inspection, capture, capture.atomic_json)
                self.assertFalse(result["accepted"])
                self.assertFalse(result["crash_complete"])
                self.assertFalse((run / "gate-pass.json").exists())
                self.assertEqual(json.loads((run / "primary-gate-status.json").read_text()), result)
                if case == "rejected":
                    self.assertEqual(result["validator_exit"], 1)
                    self.assertIn("validator rejected", result["failure"])
                else:
                    self.assertEqual(result["validator_exit"], 0)
                    self.assertIn("uncalibrated" if case == "forged-physical" else "physical inspection", result["failure"])
                with self.assertRaisesRegex(ValueError, "already present"):
                    qa.record_primary_gate(run, "synthetic-run", 42, candidate_path, snapshot,
                                           transcript["signed"], inspection, capture, capture.atomic_json)

    def test_incomplete_receipt_never_reaches_validator(self):
        transcript = synthetic_transcript()
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir(); candidate = run / "candidate.json"; candidate.write_text("{}")
            snapshot = run / "history.jsonl"
            snapshot.write_text("".join(json.dumps(row) + "\n" for row in transcript["records"][:-1]))
            def runner(*_args, **_kwargs): raise AssertionError("validator must not run")
            result = qa.record_primary_gate(run, "synthetic-run", 42, candidate, snapshot,
                                            transcript["signed"], {}, capture, capture.atomic_json, runner=runner)
            self.assertFalse(result["accepted"])
            self.assertIsNone(result["validator_exit"])
            self.assertFalse((run / "gate-pass.json").exists())

    def test_missing_candidate_is_persisted_and_exposed_by_status(self):
        from datetime import datetime, timezone
        transcript = synthetic_transcript()
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir(); snapshot = run / "history.jsonl"
            snapshot.write_text("".join(json.dumps(row) + "\n" for row in transcript["records"]))
            (run / "run-status.json").write_text(json.dumps({"phase":"collecting", "updated_at":datetime.now(timezone.utc).isoformat(),
                                                             "pane_counts":[], "returns":20, "owner_action":"wait", "failure":None}))
            result = qa.record_primary_gate(run, "synthetic-run", 42, run / "missing.json", snapshot,
                                            transcript["signed"], {}, capture, capture.atomic_json)
            self.assertFalse(result["accepted"])
            self.assertIn("outside the owned run", result["failure"])
            displayed = qa.status(run)
            self.assertEqual(displayed["phase"], "incomplete")
            self.assertEqual(displayed["failure"], result["failure"])


class DeviceQaReportTests(unittest.TestCase):
    def test_synthetic_measurements_are_labeled_and_all_physical_checks_remain_pending(self):
        transcript = synthetic_transcript(); candidate = bundle.synthetic_candidate(transcript)
        gate = {"run_id":"synthetic-run", "accepted":True, "source":"physical", "validator_exit":0, "crash_complete":True}
        cases = [{"run_id":f"case-{i}", "physical_result":"pass", "memory_result":"pass",
                  "panes":[{"columns":columns} for _ in range(panes)]}
                 for i, (panes, columns) in enumerate(((1,120),(2,120),(4,120),(1,200),(2,200)))]
        result = {"run_id":"synthetic-run", "physical_result":"pass"}
        inputs = {"run_id":"synthetic-run", "physical_results":{"japanese":"pass", "hardware_keyboard":"pass", "candidate_cursor":"pass"}}
        report = qa.assemble_device_qa("synthetic-run", "synthetic", candidate, gate, cases, result, result, result, inputs)
        self.assertIn("Synthetic fixture; no physical result", report)
        self.assertIn("300000000 / 400000000 / 100000000", report)
        self.assertEqual(report.count("- [ ] "), 8)
        self.assertNotIn("- [x]", report)
        self.assertIn("history-check.py | pending", report)
        with tempfile.TemporaryDirectory() as root:
            output = qa.write_device_qa(root, report)
            self.assertEqual(output.read_text(), report)
            with self.assertRaisesRegex(ValueError, "already exists"): qa.write_device_qa(root, report)

    def test_partial_or_other_run_evidence_cannot_become_a_pass(self):
        gate = {"run_id":"run-1", "accepted":False}
        report = qa.assemble_device_qa("run-1", "physical", {}, gate, [], None, None, None, None)
        self.assertEqual(report.count("- [ ] "), 8)
        self.assertNotIn("- [x]", report)
        self.assertIn("unverified", report)
        with self.assertRaisesRegex(ValueError, "another run"):
            qa.assemble_device_qa("different", "physical", {}, gate, [], None, None, None, None)

    def test_notification_status_distinguishes_failed_listener_from_observed_uncalibrated_sample(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); path = run / "main-recorder-readiness.json"
            def notification():
                return next(row for row in qa.calibration_status(run) if row["sample"] == "xctrace start notification")
            path.write_text(json.dumps({"ready":False,"error":"timeout"}))
            self.assertEqual(notification()["state"], "missing")
            path.write_text(json.dumps({"ready":True,"notification":{"synthetic":True}}))
            self.assertEqual(notification()["state"], "file present, parser uncalibrated")


class MatrixAssemblyTests(unittest.TestCase):
    def allocation(self):
        return {"run_id":"primary", "host":"owned-host", "core_session":"own",
                "host_run_dir":"/owned/primary", "device_run_dir":"/device/primary",
                "recorder_time_limit":600, "post_gate_reserve":600}

    def test_missing_cases_remain_pending_and_unallocated_or_early_cases_fail(self):
        import history_device_coordinator as coordinator
        allocation = self.allocation(); gate = {"run_id":"primary","accepted":False}
        expected = coordinator.matrix_cases(allocation, lambda value:value)
        results = qa.assemble_matrix_results(allocation, [], "synthetic", gate, coordinator, lambda value:value, bundle.observed_wire_ok)
        self.assertEqual([row["case_id"] for row in results], [case["manifest"]["case_id"] for case in expected])
        self.assertTrue(all(row["physical_result"] == "pending" and row["panes"] == [] for row in results))
        wrong = {"run_id":"foreign"}
        with self.assertRaisesRegex(ValueError, "outside"):
            qa.assemble_matrix_results(allocation, [wrong], "synthetic", gate, coordinator, lambda value:value, bundle.observed_wire_ok)
        with self.assertRaisesRegex(ValueError, "precede"):
            qa.assemble_matrix_results(allocation, [wrong], "physical", gate, coordinator, lambda value:value, bundle.observed_wire_ok)
        known = {"run_id":expected[0]["manifest"]["run_id"], "manifest":{}}
        with self.assertRaisesRegex(ValueError, "manifest differs"):
            qa.assemble_matrix_results(allocation, [known], "synthetic", gate, coordinator, lambda value:value, bundle.observed_wire_ok)

    def test_synthetic_case_runs_actual_matrix_join_and_stays_pending(self):
        import history_device_coordinator as coordinator
        allocation = self.allocation(); gate = {"run_id":"primary","accepted":False}
        manifest = coordinator.matrix_cases(allocation, lambda value:value)[0]["manifest"]
        run_id = manifest["run_id"]
        records = [
            {"kind":"fixture-spawned","run_id":run_id,"sequence":1,"host":"owned-host","connection_id":3,"terminal_ids":["t1","parking"]},
            {"kind":"pane-census","run_id":run_id,"sequence":2,"connection_id":3,"epoch":0,"return_index":0,
             "terminal_id":"t1","history_rows":50000,"columns":120,"live_rows":40,"oldest_seen":"t1:0009960",
             "newest_seen":"t1:0059999","contiguous":True,"duplicates":0},
            {"kind":"interval-complete","run_id":run_id,"sequence":3,"connection_id":3,"epoch":0,"return_index":0,
             "panes":[{"terminal_id":"t1","request_id":1,"payload_bytes":100}],
             "wire":{"incomplete":False,"inbound_wire":109,"outbound_wire":0,"other_wire":0,
                     "attempts":[{"terminal_id":"t1","request_id":1,"channel":1,"history":10000,"columns":120,"rows":40,
                                  "inbound_payload":100,"inbound_wire":109,"outbound_wire":0,"closed":False,"refused":False}]}},
            {"kind":"run-end","run_id":run_id,"sequence":4,"connection_id":3,"epoch":0,"completed_returns":0}]
        fixtures = [{"run_id":run_id,"terminal":"t1","phase":"idle","error":None,"emitted":60000,
                     "first":0,"last":59999,"columns":120,"live_rows":40}]
        observation = {"run_id":run_id,"manifest":manifest,"records":records,"fixtures":fixtures}
        results = qa.assemble_matrix_results(allocation, [observation], "synthetic", gate, coordinator, lambda value:value, bundle.observed_wire_ok)
        self.assertEqual(results[0]["panes"][0]["history_rows"], 50000)
        self.assertEqual(results[0]["physical_result"], "pending")
        self.assertEqual(results[0]["memory_result"], "pending")
        observation["manifest"] = {**manifest, "case_id":"other-case"}
        with self.assertRaisesRegex(ValueError, "manifest differs"):
            qa.assemble_matrix_results(allocation, [observation], "synthetic", gate, coordinator, lambda value:value, bundle.observed_wire_ok)
        observation["manifest"] = manifest
        records[1]["duplicates"] = 1
        with self.assertRaisesRegex(ValueError, "measurements disagree"):
            qa.assemble_matrix_results(allocation, [observation], "synthetic", gate, coordinator, lambda value:value, bundle.observed_wire_ok)


class RetainedQaAdapterTests(unittest.TestCase):
    def test_actual_synthetic_producer_validator_and_report_never_create_physical_pass(self):
        transcript = synthetic_transcript()
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir()
            produced = bundle.produce_candidate(run, transcript, "a" * 40, "b" * 40)
            self.assertEqual(produced["validator_exit"], 0)
            snapshot = run / "history.jsonl"
            snapshot.write_text("".join(json.dumps(row) + "\n" for row in transcript["records"]))
            inspection = {"source":"synthetic", "run_id":"synthetic-run", "pid":42,
                          "end_sequence":len(transcript["records"])}
            gate = qa.record_primary_gate(run, "synthetic-run", 42, Path(produced["candidate"]), snapshot,
                                          transcript["signed"], inspection, capture, capture.atomic_json)
            self.assertFalse(gate["accepted"])
            report = qa.emit_retained_device_qa(run, [], None, None, None, None)
            content = report.read_text()
            self.assertIn("Synthetic fixture; no physical result", content)
            self.assertEqual(content.count("- [ ] "), 8)
            self.assertNotIn("- [x]", content)
            self.assertFalse((run / "gate-pass.json").exists())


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
            with mock.patch.object(self.cli, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli, "cleanup_fixtures") as cleanup:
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
            with mock.patch.object(self.cli, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli, "allocated_core_status") as core:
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
            with mock.patch.object(self.cli, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli, "allocated_core_status", return_value=before) as core, \
                 mock.patch.object(self.cli, "app_manifest", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli, "coordinate_snapshot", return_value={"complete":True}), \
                 mock.patch.object(self.cli, "qa_module", return_value=qa_adapter), \
                 mock.patch.object(self.cli, "status", side_effect=lambda path:json.loads((Path(path) / "run-status.json").read_text())), \
                 mock.patch.object(self.cli, "cleanup_fixtures") as cleanup:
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
            with mock.patch.object(self.cli, "validate_allocation", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli, "cleanup_fixtures") as cleanup:
                with self.assertRaisesRegex(ValueError, "start failed"):
                    self.cli.run_prepared_primary(run, capture=capture_adapter, coordinator=coordinator, recorder=recorder)
            recorder.stop_listener.assert_called_once_with(listener)
            recorder.verify_listener_stopped.assert_called_once()
            recorder.wait_main_trace.assert_not_called()
            cleanup.assert_not_called()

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
            with mock.patch.object(self.cli, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli, "allocated_core_status", return_value=before), \
                 mock.patch.object(self.cli, "app_manifest", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli, "cleanup_fixtures") as cleanup:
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
            with mock.patch.object(self.cli, "validate_allocation", return_value=allocation), \
                 mock.patch.object(self.cli, "allocated_core_status", return_value=before), \
                 mock.patch.object(self.cli, "app_manifest", return_value={"run_id":run.name}), \
                 mock.patch.object(self.cli, "cleanup_fixtures") as cleanup:
                with self.assertRaisesRegex(ValueError, "final owned app process is not verified live"):
                    self.cli.run_prepared_primary(run, capture=adapter, coordinator=coordinator, recorder=recorder)
            coordinator.collect_owned_crash_inventory.assert_not_called()
            cleanup.assert_called_once()


class PrimaryFinalizationTests(unittest.TestCase):
    def test_actual_producer_validator_and_report_join_remains_synthetic(self):
        transcript = synthetic_transcript()
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir()
            snapshot = run / "history.jsonl"
            snapshot.write_text("".join(json.dumps(row) + "\n" for row in transcript["records"]))
            inspection = {"source":"synthetic","run_id":"synthetic-run","pid":42,
                          "end_sequence":len(transcript["records"])}
            result = qa.finalize_primary_evidence(run, transcript, snapshot, transcript["signed"], inspection,
                                                  bundle, capture, capture.atomic_json)
            self.assertEqual(result["validator_exit"], 0)
            self.assertFalse(result["gate"]["accepted"])
            self.assertEqual(json.loads((run / "primary-inspection.json").read_text()), inspection)
            self.assertIn("Synthetic fixture; no physical result", Path(result["report"]).read_text())
            self.assertFalse((run / "gate-pass.json").exists())

    def test_synthetic_source_cannot_be_relabelled_physical(self):
        transcript = synthetic_transcript()
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir()
            snapshot = run / "history.jsonl"
            snapshot.write_text("".join(json.dumps(row) + "\n" for row in transcript["records"]))
            inspection = {"source":"physical","run_id":"synthetic-run","pid":42,"end_sequence":len(transcript["records"])}
            from unittest import mock
            with mock.patch.object(bundle, "produce_candidate", side_effect=AssertionError("source gate bypassed")):
                with self.assertRaisesRegex(ValueError, "evidence source"):
                    qa.finalize_primary_evidence(run, transcript, snapshot, transcript["signed"], inspection,
                                                 bundle, capture, capture.atomic_json)
            self.assertFalse((run / "device-qa.md").exists())


class PostGatePlanTests(unittest.TestCase):
    def test_synthetic_state_machine_orders_physical_actions_before_matrix_cases(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        allocation = MatrixAssemblyTests().allocation()
        gate = {"run_id":"primary","source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,"last_sequence":10}
        scroll = {"run_id":"primary","physical_result":"pass"}
        inputs = {"run_id":"primary","physical_results":{"japanese":"pass","hardware_keyboard":"pass","candidate_cursor":"pass"}}
        editor = {"run_id":"primary","observed_editor_entry":True,"observed_zero_history":True,"owner_confirmed":True,"physical_result":"unverified"}
        detach = {"kind":"qa-detach","run_id":"primary","sequence":11}
        reconnect = {"run_id":"primary","result":"complete","physical_result":"pending"}
        launch = {"pid":42}; device = "device-id"; cases = []
        def decide(scroll_value=None, input_value=None, editor_value=None, detach_value=None, reconnect_value=None, end=None):
            return qa.next_post_gate_action("primary",gate,scroll_value,input_value,editor_value,detach_value,reconnect_value,end,
                                            launch,device,cases,allocation,coordinator,lambda value:value)
        self.assertEqual(decide()["phase"], "pending-primary")
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            self.assertIn("touch-scroll", decide()["owner_action"])
            self.assertIn("Japanese composition", decide(scroll)["owner_action"])
            self.assertIn("live editor", decide(scroll,inputs)["owner_action"])
            self.assertIn("disconnect and reconnect", decide(scroll,inputs,editor)["owner_action"])
            with self.assertRaisesRegex(ValueError, "does not follow"):
                decide(scroll,inputs,editor,{**detach,"sequence":10})
            self.assertIn("reconnect replay", decide(scroll,inputs,editor,detach)["owner_action"])
            self.assertEqual(decide(scroll,inputs,editor,detach,reconnect)["automatic"], "terminate-primary")
            primary_end = {"pid":42,"device":device,"reason":"post-inspection case transition","complete":True,"exit_observed":True}
            self.assertEqual(decide(scroll,inputs,editor,detach,reconnect,primary_end)["automatic"], "run-case-1")
            first = coordinator.matrix_cases(allocation, lambda value:value)[0]["manifest"]
            cases.append({"run_id":first["run_id"],"launch":{"pid":55}})
            self.assertIn("matrix measurement", decide(scroll,inputs,editor,detach,reconnect,primary_end)["owner_action"])
            cases[0]["inspection"] = {"pid":55,"device":device,"trace_complete":True,"process_complete":True,"crash_complete":True}
            cases[0]["qa"] = {"run_id":first["run_id"],"memory_result":"pass"}
            self.assertEqual(decide(scroll,inputs,editor,detach,reconnect,primary_end)["automatic"], "terminate-case-1")
            cases[0]["planned_end"] = {"pid":55,"device":device,"reason":"post-inspection case transition","complete":True,"exit_observed":True}
            self.assertEqual(decide(scroll,inputs,editor,detach,reconnect,primary_end)["automatic"], "run-case-2")
            cases[0]["planned_end"]["pid"] = 56
            with self.assertRaisesRegex(ValueError, "exit is not verified"):
                decide(scroll,inputs,editor,detach,reconnect,primary_end)

    def test_synthetic_or_incomplete_primary_gate_never_prompts_physical_action(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        allocation = MatrixAssemblyTests().allocation()
        gate = {"run_id":"primary","source":"synthetic","accepted":True,"validator_exit":0,"crash_complete":True,"last_sequence":10}
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            result = qa.next_post_gate_action("primary",gate,None,None,None,None,None,None,{"pid":42},"device-id",[],allocation,coordinator,lambda value:value)
        self.assertEqual(result["phase"], "pending-primary")
        self.assertIsNone(result["automatic"])
