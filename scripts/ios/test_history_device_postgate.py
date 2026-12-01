"""Post-gate orchestration tests use synthetic evidence only."""

import json
from pathlib import Path
import tempfile
import unittest

import history_device_postgate as postgate
import history_device_qa as qa
import history_device_runtime as runtime


class MatrixConnectTests(unittest.TestCase):
    def test_matrix_uses_primary_metric_with_its_gate_bound_digests(self):
        import hashlib
        with tempfile.TemporaryDirectory() as root:
            run = Path(root).resolve(strict=True); candidate = run / "bundle.physical.json"
            qa._qa_write_once(candidate, {"memory":{"metric":"observed-schema:column:bytes"}})
            digest = hashlib.sha256(candidate.read_bytes()).hexdigest()
            qa._qa_write_once(run / "validator-status.json", {"source":"physical","candidate":str(candidate),"candidate_sha256":digest})
            producer_digest = hashlib.sha256((run / "validator-status.json").read_bytes()).hexdigest()
            gate = {"candidate":str(candidate),"candidate_sha256":digest,"producer_sha256":producer_digest}
            self.assertEqual(postgate.selected_primary_metric(run, gate, qa), "observed-schema:column:bytes")
            runtime.atomic_json(candidate, {"memory":{"metric":"different"}})
            with self.assertRaisesRegex(ValueError, "metric provenance"): postgate.selected_primary_metric(run, gate, qa)
            altered = hashlib.sha256(candidate.read_bytes()).hexdigest()
            runtime.atomic_json(run / "validator-status.json", {"source":"physical","candidate":str(candidate),"candidate_sha256":altered})
            with self.assertRaisesRegex(ValueError, "metric provenance"): postgate.selected_primary_metric(run, gate, qa)

    def test_local_recorder_prompt_requires_the_same_live_owned_handle(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); started = {"complete":True,"address":None,"pid":12,"argv":["xctrace"],"local_created_ns":7}
            (run / "main-recorder-start.json").write_text(json.dumps(started))
            ready = {"ready":True,"calibrated":True,"physical_ready":True,"recorder_created_ns":7}
            for case in ("ok","exited","pid","argv","time","missing"):
                with self.subTest(case=case):
                    process = mock.Mock(); process.pid = 13 if case == "pid" else 12
                    process.args = ["other"] if case == "argv" else ["xctrace"]
                    process.poll.return_value = 0 if case == "exited" else None
                    observed = {**ready,"recorder_created_ns":8} if case == "time" else ready
                    capture = mock.Mock()
                    if case == "ok":
                        result = coordinator.probe_gate_recorder(run, run, {"device_exec_prefix":[]}, observed, capture, process=process)
                        self.assertTrue(result["recorder_live"])
                        self.assertEqual(capture.atomic_json.call_args.args[1]["pid"], 12)
                    else:
                        with self.assertRaisesRegex(ValueError, "local recorder"):
                            coordinator.probe_gate_recorder(run, run, {"device_exec_prefix":[]}, observed, capture,
                                                            process=None if case == "missing" else process)
                    capture.run_literal.assert_not_called()

    def test_matrix_inspection_checks_live_process_then_collects_crash_inventories(self):
        from unittest import mock
        for running in (False, True):
            with self.subTest(running=running), tempfile.TemporaryDirectory() as root:
                primary = Path(root); case = primary / "case-run"; case.mkdir(mode=0o700); (case / "device").mkdir(mode=0o700)
                qa._qa_write_once(case / "device/launch-status.json", {"pid":77,"complete":True})
                selected = {"allocation":{"run_id":case.name},"manifest":{"run_id":case.name}}
                coordinator = mock.Mock(); coordinator.collect_owned_process_sample.return_value = {"calibrated":True,"running":running}
                measure = mock.Mock(return_value=("measurement","inspection"))
                adapter = postgate.MatrixCaptureAdapter(primary, case, {}, selected, "device", "udid", {}, {}, measure,
                    runtime=mock.Mock(), qa=qa, coordinator=coordinator, recorder=mock.Mock(), bundle=mock.Mock(), capture=mock.Mock(), runner=mock.Mock())
                if running:
                    self.assertEqual(adapter.measure_and_inspect({}), ("measurement","inspection"))
                    self.assertEqual([call.args[4] for call in coordinator.collect_owned_crash_inventory.call_args_list], ["after","final"])
                    self.assertTrue(all(call.kwargs["expected_returns"] == 0 for call in coordinator.collect_owned_crash_inventory.call_args_list))
                else:
                    with self.assertRaisesRegex(ValueError, "lost before inspection"): adapter.measure_and_inspect({})
                    coordinator.collect_owned_crash_inventory.assert_not_called(); measure.assert_not_called()

    def test_matrix_crash_inventory_requires_zero_return_end(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        for returns in (0, 20):
            with self.subTest(returns=returns), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "case-run"; run.mkdir(mode=0o700); (run / "device-evidence").mkdir(mode=0o700)
                runtime.atomic_json(run / "device-evidence/launch-status.json", {"pid":77,"complete":True})
                snapshot = run / "history.jsonl"; snapshot.write_text("synthetic")
                allocation = {"run_id":run.name,"device_run_dir":"/checkout/target/history-runs/" + run.name,
                              "device_exec_prefix":[],"device_machine":""}
                status = {"phase":"after","device":"device","capture_complete":True,"calibrated":False,
                          "reports_complete":False,"monotonic_start_ns":1,"monotonic_end_ns":2}
                capture = mock.Mock(); capture.parse_receipt_prefix.return_value = [{"kind":"run-end","completed_returns":returns}]
                capture.run_literal.return_value = json.dumps(status)
                def pull(_run, source, target, *_args):
                    target.write_text(json.dumps(status if str(source).endswith("-status.json") else {}))
                capture.pull_text.side_effect = pull
                if returns == 0:
                    result = coordinator.collect_owned_crash_inventory(run, allocation, "device", 77, "after", snapshot, capture, expected_returns=0)
                    self.assertTrue(result["capture_complete"]); capture.parse_completed_receipts.assert_not_called()
                else:
                    with self.assertRaisesRegex(ValueError, "matrix end"):
                        coordinator.collect_owned_crash_inventory(run, allocation, "device", 77, "after", snapshot, capture, expected_returns=0)
                    capture.run_literal.assert_not_called()

    def test_matrix_trace_failure_reaps_only_owned_recorder_naturally(self):
        from unittest import mock
        class RecorderFailure(Exception): pass
        with tempfile.TemporaryDirectory() as root:
            primary = Path(root); case = primary / "case-run"; case.mkdir(mode=0o700)
            qa._qa_write_once(primary / "gate-pass.json", {"run_id":primary.name})
            manifest = {"run_id":case.name,"case":"matrix"}
            adapter = mock.Mock(); adapter.launch_receipt.return_value = {"pid":77,"complete":True}
            adapter.start_trace.side_effect = RecorderFailure("trace failed")
            coordinator = mock.Mock(); coordinator.validate_app_manifest.return_value = manifest
            with mock.patch.object(qa, "_physical_gate", return_value="physical"):
                result = postgate.drive_matrix_case(primary, case, manifest, "device", adapter, qa=qa, coordinator=coordinator,
                    write_status=runtime.atomic_json, clock={})
            self.assertEqual(result["state"], "incomplete"); self.assertEqual(result["error"], "trace failed")
            adapter.finish_incomplete.assert_called_once(); adapter.terminate.assert_not_called()

    def test_postgate_persists_adapter_specific_failures(self):
        from unittest import mock
        class AdapterFailure(Exception): pass
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); qa._qa_write_once(run / "gate-pass.json", {"run_id":run.name})
            adapter = mock.Mock(); adapter.read_state.side_effect = AdapterFailure("device read failed")
            with mock.patch.object(qa, "_physical_gate", return_value="physical"):
                result = postgate.drive_postgate(run, {}, "device", adapter, qa=qa, coordinator=mock.Mock(),
                    validate_allocation=lambda value:value, write_status=runtime.atomic_json)
            self.assertEqual(result["state"], "incomplete"); self.assertEqual(result["reason"], "device read failed")
            self.assertEqual(json.loads((run / "postgate-status.json").read_text()), result)

    def test_primary_evidence_requires_calibration_and_same_physical_identity(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); extractor = mock.Mock()
            with mock.patch.object(postgate, "physical_primary_extraction", extractor):
                with self.assertRaisesRegex(ValueError, "uncalibrated"):
                    postgate.prepare_primary_evidence(run, {}, "device", 42, {}, run / "snapshot", qa=qa, capture=mock.Mock(), write_status=runtime.atomic_json)
            extractor.assert_not_called()
            extractor.return_value = {"transcript":{"source":"synthetic"},"inspection":{"source":"synthetic"}}
            with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True), \
                 mock.patch.object(postgate, "physical_primary_extraction", extractor), \
                 mock.patch.object(postgate, "collect_device_inspection") as collect:
                with self.assertRaisesRegex(ValueError, "different identity"):
                    postgate.prepare_primary_evidence(run, {}, "device", 42, {}, run / "snapshot", qa=qa, capture=mock.Mock(), write_status=runtime.atomic_json)
                collect.assert_not_called()
            inspection = {"source":"physical","run_id":run.name,"pid":42,"device":"device","end_sequence":10}
            extraction = {"transcript":{"source":"physical"},"inspection":inspection,"remote_artifacts":{"trace":"t","process":"p","crashes":"c"}}
            allocation = {"device_run_dir":"/device/run"}
            with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True), \
                 mock.patch.object(postgate, "physical_primary_extraction", return_value=extraction), \
                 mock.patch.object(postgate, "collect_device_inspection", return_value={"complete":True}) as collect:
                transcript, observed = postgate.prepare_primary_evidence(run, allocation, "device", 42, {}, run / "snapshot",
                    qa=qa, capture=mock.Mock(), write_status=runtime.atomic_json)
            self.assertEqual(transcript["source"], "physical"); self.assertEqual(observed, inspection)
            self.assertEqual(collect.call_args.args[2], {"run_id":run.name,"pid":42,"device":"device","end_sequence":10})

    def test_long_running_action_refreshes_only_its_running_status(self):
        import os
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); path = run / "postgate-status.json"
            qa._qa_write_once(path, {"run_id":run.name,"state":"running","reason":None}); os.utime(path, (1, 1))
            postgate.heartbeat_postgate(run, qa, runtime.atomic_json)
            self.assertGreater(path.stat().st_mtime, 1)
            runtime.atomic_json(path, {"run_id":run.name,"state":"incomplete"})
            with self.assertRaisesRegex(ValueError, "status changed"): postgate.heartbeat_postgate(run, qa, runtime.atomic_json)

    def test_matrix_capture_blocks_prompt_until_owned_process_is_calibrated(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            primary = Path(root); case = primary / "case-run"; case.mkdir(mode=0o700); (case / "device").mkdir(mode=0o700)
            qa._qa_write_once(case / "device/launch-status.json", {"pid":77,"complete":True})
            selected = {"allocation":{"run_id":case.name},"manifest":{"run_id":case.name,"case_id":"matrix-1x120"}}
            runtime_adapter, coordinator, recorder = (mock.Mock() for _ in range(3))
            runtime_adapter.allocated_core_status.side_effect = ValueError("unexpected core probe")
            listener = {"registration":{}}; recorder.start_listener.return_value = listener
            recorder.start_main_trace.return_value = ({"pid":9}, object())
            recorder.wait_trace_ready.return_value = {key:True for key in ("ready","calibrated","physical_ready","recorder_live")}
            coordinator.collect_owned_process_sample.return_value = {"calibrated":False,"running":None}
            adapter = postgate.MatrixCaptureAdapter(primary, case, {}, selected, "device", "udid", {}, {}, mock.Mock(),
                runtime=runtime_adapter, qa=qa, coordinator=coordinator, recorder=recorder, bundle=mock.Mock(), capture=mock.Mock(), runner=mock.Mock())
            ready = adapter.start_trace(adapter.launch_receipt())
            with self.assertRaisesRegex(ValueError, "not verified live"): adapter.prepare_before_attach(ready)
            runtime_adapter.allocated_core_status.assert_not_called(); coordinator.prepare_connect_prompt.assert_not_called()
            coordinator.collect_owned_process_sample.return_value = {"calibrated":True,"running":True}
            runtime_adapter.allocated_core_status.side_effect = [{"identity":{}},{"identity":{}}]
            adapter.primary_allocation = {"expected_host_core":{"core_id":"core"}}
            coordinator.probe_gate_recorder.return_value = {**ready,"recorder_live":True}
            prepared = adapter.prepare_before_attach(ready)
            self.assertEqual(prepared["expected_core"], {"core_id":"core"})
            self.assertTrue(prepared["readiness"]["recorder_live"])
            coordinator.prepare_connect_prompt.assert_called_once()

    def test_matrix_capture_waits_for_real_fill_while_recorder_is_live(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            primary = Path(root); case = primary / "case-run"; case.mkdir(mode=0o700)
            selected = {"allocation":{"run_id":case.name,"host_exec_prefix":[]},"manifest":{"run_id":case.name,"case_id":"matrix-1x120"}}
            runtime_adapter, coordinator, recorder = (mock.Mock() for _ in range(3))
            runtime_adapter.status.return_value = {"phase":"matrix"}
            adapter = postgate.MatrixCaptureAdapter(primary, case, {}, selected, "device", "udid", {}, {}, mock.Mock(),
                runtime=runtime_adapter, qa=qa, coordinator=coordinator, recorder=recorder, bundle=mock.Mock(), capture=mock.Mock(), runner=mock.Mock())
            adapter.started, adapter.process = {}, object()
            adapter.first = {"monotonic_start_ms":1,"identity":{}}; adapter.before = {"monotonic_start_ms":2,"identity":{}}
            records = [{"kind":"fixture-spawned"},{"kind":"run-end","sequence":10}]
            def snapshot(): adapter.index = 1; adapter.records = records; return records
            adapter._snapshot = snapshot
            coordinator.read_host_fixtures.return_value = [{"terminal":"t1"}]
            def wait(_case, _allocation, _started, _process, progress, **kwargs):
                self.assertFalse(kwargs["completion_at_close"]()); self.assertEqual(progress(), 0)
                self.assertTrue(kwargs["completion_at_close"]()); self.assertEqual(kwargs["expected_returns"], 0)
            recorder.wait_main_trace.side_effect = wait
            result = adapter.capture_after_connection()
            self.assertEqual(result["end_sequence"], 10)
            coordinator.advance_fixture_fill.assert_called_once(); coordinator.matrix_qa_join.assert_called_once()

    def test_postgate_factory_refuses_uncalibrated_primary_before_sampling(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); qa._qa_write_once(run / "gate-pass.json", {"run_id":run.name})
            runtime_adapter = mock.Mock()
            with self.assertRaisesRegex(ValueError, "not verified"):
                postgate.run_verified_primary(run, {}, "device", "udid", 42, 1, runtime=runtime_adapter, qa=qa,
                    coordinator=mock.Mock(), recorder=mock.Mock(), bundle=mock.Mock(), capture=mock.Mock(), runner=mock.Mock())
            runtime_adapter.app_manifest.assert_not_called()

    def test_matrix_snapshot_accepts_one_pane_and_rejects_changed_prefix(self):
        for rewritten in (False, True):
            with self.subTest(rewritten=rewritten), tempfile.TemporaryDirectory() as root:
                case = Path(root) / "case-run"; case.mkdir(mode=0o700); (case / "device").mkdir(mode=0o700)
                first = {"kind":"run-start","run_id":case.name,"pid":77,"sequence":1}
                spawned = {"kind":"fixture-spawned","run_id":case.name,"pid":77,"sequence":2,"terminal_ids":["t1","parking"]}
                previous = (json.dumps(first) + "\n").encode(); (case / "device/history-start.jsonl").write_bytes(previous)
                snapshot = (json.dumps({**first,"pid":78} if rewritten else first) + "\n" + json.dumps(spawned) + "\n").encode()
                allocation = {"run_id":case.name,"device_run_dir":"/checkout/target/history-runs/" + case.name,
                              "device_exec_prefix":["device"],"device_machine":"mini"}
                class FakeCapture:
                    CaptureError = ValueError
                    def parse_receipt_prefix(self, path, _run, _pid): return [json.loads(line) for line in path.read_text().splitlines()]
                    def run_literal(self, prefix, argv, destination): self.argv = argv
                    def pull_text(self, _case, source, target, machine, prefix):
                        if str(source).endswith(".jsonl"): data = snapshot
                        elif str(source).endswith("-status.json"): data = json.dumps({"complete":True,"index":1,"last_sequence":2}).encode()
                        else: data = b"{}"
                        target.write_bytes(data)
                capture = FakeCapture()
                if rewritten:
                    with self.assertRaisesRegex(ValueError, "rewritten"):
                        postgate.coordinate_matrix_snapshot(case, allocation, 77, 1, qa=qa, capture=capture, write_status=runtime.atomic_json)
                else:
                    records = postgate.coordinate_matrix_snapshot(case, allocation, 77, 1, qa=qa, capture=capture, write_status=runtime.atomic_json)
                    self.assertEqual(records[-1]["terminal_ids"], ["t1","parking"])
                    self.assertIn("device-snapshot", capture.argv)

    def test_matrix_lifecycle_requires_primary_exit_and_stops_on_case_failure(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); gate = {"run_id":run.name,"pid":42,"last_sequence":99}
            qa._qa_write_once(run / "gate-pass.json", gate)
            inspection = run / "device-inspections" / run.name; inspection.mkdir(parents=True, mode=0o700)
            (run / "device-inspections").chmod(0o700)
            qa._qa_write_once(inspection / "coordinator-status.json", {"run_id":run.name,"complete":True,"inspection":"receipt","artifacts":{}})
            runtime_adapter = mock.Mock(); runtime_adapter.matrix_cases.return_value = [{"manifest":{"run_id":"case-run"}}]
            allocation = {"device_run_dir":"/checkout/target/history-runs/" + run.name}
            lifecycle = postgate.MatrixLifecycle(run, allocation, "device", mock.Mock(), mock.Mock(return_value=(mock.Mock(), {})),
                qa=qa, coordinator=mock.Mock(), runtime=runtime_adapter, bundle=mock.Mock(), capture=mock.Mock(), runner=mock.Mock())
            ended = {"pid":42,"device":"device","complete":True,"exit_observed":True,"reason":"post-inspection case transition"}
            with mock.patch.object(qa, "_physical_gate", return_value="physical"), \
                 mock.patch.object(postgate, "authorize_termination", return_value={"complete":True,"receipt":ended}), \
                 mock.patch.object(postgate, "drive_matrix_case", return_value={"state":"incomplete","error":"trace failed"}):
                with self.assertRaisesRegex(ValueError, "out of order"): lifecycle.perform("run-case-1")
                runtime_adapter.coordinate_matrix_case.assert_not_called()
                lifecycle.perform("terminate-primary")
                with self.assertRaisesRegex(ValueError, "trace failed"): lifecycle.perform("run-case-1")
            self.assertEqual(lifecycle.read_state()["primary_end"], ended)
            self.assertEqual(lifecycle.read_state()["cases"], [])
            runtime_adapter.coordinate_matrix_case.assert_called_once()

    def test_verified_reconnect_enables_cleanup_action(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        gate = {"run_id":"run","source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,
                "pid":42,"launch_id":"launch","last_sequence":10}
        scroll = {"run_id":"run","physical_result":"pass"}
        inputs = {"run_id":"run","physical_results":{"japanese":"pass","hardware_keyboard":"pass","candidate_cursor":"pass"}}
        editor = {"run_id":"run","observed_editor_entry":True,"observed_zero_history":True,"owner_confirmed":True}
        detach = {"kind":"qa-detach","run_id":"run","pid":42,"launch_id":"launch","sequence":11}
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            result = qa.next_post_gate_action("run",gate,scroll,inputs,editor,detach,None,None,{"pid":42},"device",[],{},
                                              coordinator,lambda value:value,reconnect_ready=True)
        self.assertEqual(result["automatic"], "finish-reconnect")

    def test_reconnect_replay_is_verified_before_owned_fixture_cleanup(self):
        from unittest import mock
        for valid in (False, True):
            with self.subTest(valid=valid), tempfile.TemporaryDirectory() as root:
                run = Path(root); gate = {"run_id":run.name,"pid":42,"launch_id":"launch"}
                qa._qa_write_once(run / "gate-pass.json", gate)
                sample = {"run_id":run.name,"pid":42,"launch_id":"launch","calibrated":True,"running":True,
                          "fixture_current":True,"backgrounded":False,"events":[],"event_cursor":20,
                          "spawned":{},"fixture":{},"fixtures":[]}
                coordinator = mock.Mock(); coordinator.reconnect_qa_join.return_value = {"result":"complete" if valid else "not run"}
                coordinator.record_reconnect_qa.return_value = {"run_id":run.name,"result":"complete"}
                runtime_adapter = mock.Mock(); runtime_adapter.cleanup_fixtures.return_value = {"run_id":run.name,"complete":True}
                with mock.patch.object(qa, "_physical_gate", return_value="physical"):
                    if valid:
                        result = postgate.complete_reconnect(run, {}, lambda _:sample, qa=qa, coordinator=coordinator,
                            runtime=runtime_adapter, bundle=mock.Mock(), capture=mock.Mock())
                        self.assertEqual(result["result"], "complete")
                        runtime_adapter.cleanup_fixtures.assert_called_once(); coordinator.record_reconnect_qa.assert_called_once()
                    else:
                        with self.assertRaisesRegex(ValueError, "not verified"):
                            postgate.complete_reconnect(run, {}, lambda _:sample, qa=qa, coordinator=coordinator,
                                runtime=runtime_adapter, bundle=mock.Mock(), capture=mock.Mock())
                        runtime_adapter.cleanup_fixtures.assert_not_called(); coordinator.record_reconnect_qa.assert_not_called()

    def test_qa_sampler_uses_a_valid_core_observation_phase(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); identity = {"core_id":"a" * 32,"holder_instance":"b" * 32,"pid":42,"uptime_ms":100000}
            runtime.atomic_json(run / "core-status-preflight-receipt.json", {"complete":True,"identity":identity,"monotonic_start_ms":0})
            namespace = {"expected_host_core":identity,"host_run_dir":"/host","host_runtime_dir":"/host/runtime",
                         "host_state_dir":"/host/state","host_socket":"/host/runtime/core.sock","core_session":"space"}
            bundle = mock.Mock(); bundle.validate_host_namespace.return_value = namespace; bundle.HOST_CORE_PROBE = "probe"
            capture = mock.Mock(); capture.run_literal.return_value = json.dumps({"connected":True,"error":None,"status":{}})
            capture.core_identity.return_value = dict(identity)
            result = coordinator.allocated_core_status(run, f"qa-{run.name}-000005", {"host_exec_prefix":[]}, "a" * 32,
                capture, mock.Mock(), bundle_loader=lambda:bundle, status_reader=mock.Mock(), write_status=runtime.atomic_json)
            self.assertTrue(result["complete"]); self.assertTrue(result["hello_verified"])

    def test_matrix_driver_orders_trace_prompt_measurement_and_owned_end(self):
        import hashlib
        from unittest import mock
        for scenario in ("success", "timeout", "replaced", "wrong-digest"):
            with self.subTest(scenario=scenario), tempfile.TemporaryDirectory() as root:
                timeout = scenario == "timeout"
                primary = Path(root); case = primary / "case-run"; case.mkdir(mode=0o700)
                gate = {"run_id":primary.name,"source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,
                        "pid":42,"launch_id":"primary-launch","last_sequence":99}
                qa._qa_write_once(primary / "gate-pass.json", gate)
                manifest = {"run_id":case.name,"case":"matrix","host":"host","core_session":"space"}
                expected = {"run_id":case.name,"pid":77,"device":"device","end_sequence":15}
                artifacts, hashes = {}, {}
                for name in ("trace","process","crashes"):
                    path = primary / f"{name}.txt"; path.write_bytes(name.encode()); path.chmod(0o600)
                    artifacts[name] = path; hashes[name] = hashlib.sha256(name.encode()).hexdigest()
                receipt = {**expected,"source":"physical","trace_complete":True,"process_complete":True,"crash_complete":True,"artifacts":hashes}
                qa._qa_write_once(primary / "inspection.json", receipt)
                measurement = {"run_id":case.name,"pid":77,"source":"synthetic","calibrated":True,"complete":True,
                               "metric":"rss","sample_count":2,"baseline_bytes":100,"peak_bytes":120,"trace_sha256":hashes["trace"]}
                if scenario == "wrong-digest": measurement["trace_sha256"] = "0" * 64
                event = {"kind":"qa-connect-request","run_id":case.name,"host":"host","core_session":"space","time":10.2}
                adapter = mock.Mock(); adapter.launch_receipt.return_value = {"pid":77,"complete":True}
                adapter.start_trace.return_value = {key:True for key in ("ready","calibrated","physical_ready","recorder_live")}
                adapter.prepare_before_attach.return_value = {"expected_core":{"core_id":"core"}, "readiness":adapter.start_trace.return_value}
                observations = [[], [] if timeout else [event]]
                adapter.observe.side_effect = lambda:observations.pop(0) if observations else []
                records = [{"kind":"run-start","run_id":case.name,"pid":77,"launch_id":"case-launch","sequence":1},
                           {"kind":"run-end","run_id":case.name,"pid":77,"launch_id":"case-launch","sequence":15}]
                if scenario == "replaced": records[-1]["pid"] = 78
                adapter.capture_after_connection.return_value = {"records":records,"fixtures":[],"end_sequence":15}
                adapter.measure_and_inspect.return_value = (measurement,{"receipt":primary / "inspection.json","artifacts":artifacts})
                adapter.terminate.return_value = {"pid":77,"device":"device","reason":"post-inspection case transition","complete":True,"exit_observed":True}
                coordinator = mock.Mock(); coordinator.validate_app_manifest.return_value = manifest
                coordinator.validate_connect_prompt.return_value = ({"connect_authorized":True}, {})
                coordinator.matrix_qa_join.return_value = {"run_id":case.name,"physical_result":"pending","memory_result":"pending","panes":[]}
                ticks = iter((0, 0, 121)); clock = {"calibrated":True,"offset_ns":0,"uncertainty_ns":100_000_000}
                with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
                    outcome = postgate.drive_matrix_case(primary, case, manifest, "device", adapter, qa=qa, coordinator=coordinator,
                        write_status=runtime.atomic_json, clock=clock, source="synthetic", monotonic=lambda:next(ticks),
                        sleep=lambda _:None, wall_ns=lambda:10_000_000_000)
                self.assertEqual(outcome["state"], "synthetic" if scenario == "success" else "incomplete")
                if scenario != "success":
                    if timeout: adapter.capture_after_connection.assert_not_called()
                    adapter.terminate.assert_not_called()
                else:
                    self.assertEqual(outcome["qa"]["physical_result"], "pending")
                    self.assertEqual(outcome["qa"]["memory_result"], "pending")
                    adapter.terminate.assert_not_called()
                self.assertEqual([call[0] for call in adapter.method_calls[:3]], ["launch_receipt", "start_trace", "prepare_before_attach"])

    def test_matrix_recorder_requires_fill_completion_while_live(self):
        from unittest import mock
        import history_device_recorder as recorder
        for completed in (True, False):
            with self.subTest(completed=completed), tempfile.TemporaryDirectory() as root:
                run = Path(root); started = {"complete":True,"pid":321,"address":None,"limit_seconds":5,
                                             "monotonic_start":0,"trace":"trace"}
                (run / "main-recorder-start.json").write_text(json.dumps(started))
                process = mock.Mock(); process.pid = 321; process.poll.side_effect = [None, 0]
                kwargs = dict(monotonic=lambda:0, sleep=lambda _:None, inventory=lambda *_:None,
                              expected_returns=0, completion_at_close=lambda:completed)
                if completed:
                    result = recorder.wait_main_trace(run, {"recorder_time_limit":5,"device_exec_prefix":[]}, started, process, lambda:0, **kwargs)
                    self.assertTrue(result["complete"])
                else:
                    with self.assertRaisesRegex(recorder.CaptureError, "before matrix fill"):
                        recorder.wait_main_trace(run, {"recorder_time_limit":5,"device_exec_prefix":[]}, started, process, lambda:0, **kwargs)
                process.terminate.assert_not_called(); process.kill.assert_not_called()
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(recorder.CaptureError, "completion proof"):
                recorder.wait_main_trace(root, {}, {}, None, lambda:0, expected_returns=0)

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
            run = Path(root).resolve(strict=True); gate = {"run_id":run.name,"pid":42,"launch_id":"launch","last_sequence":10}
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

