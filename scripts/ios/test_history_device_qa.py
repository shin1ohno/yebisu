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
    def test_postgate_incomplete_and_stale_run_surface_in_status(self):
        import os
        from datetime import datetime, timezone
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            (run / "run-status.json").write_text(json.dumps({"phase":"physical-qa", "updated_at":datetime.now(timezone.utc).isoformat(),
                "pane_counts":[], "returns":20, "owner_action":"wait", "failure":None}))
            receipt = run / "postgate-status.json"
            receipt.write_text(json.dumps({"run_id":run.name, "state":"incomplete", "reason":"fixture lost"}))
            self.assertEqual(qa.status(run)["failure"], "fixture lost")
            receipt.write_text(json.dumps({"run_id":run.name, "state":"running", "reason":None}))
            os.utime(receipt, (1, 1))
            observed = qa.status(run)
            self.assertTrue(observed["stale"])
            self.assertIn("post-gate status", observed["stale_detail"])
            receipt.write_text(json.dumps({"run_id":run.name, "state":"unexpected"}))
            self.assertEqual(qa.status(run)["failure"], "invalid post-gate status state")

    def test_matrix_prompt_requires_trace_and_preconnect_before_publishing(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); manifest = {"run_id":run.name, "case":"matrix", "host":"host", "core_session":"space"}
            readiness = {key:True for key in ("ready", "calibrated", "physical_ready", "recorder_live")}
            coordinator = mock.Mock(); coordinator.validate_connect_prompt.return_value = ({"connect_authorized":True}, {})
            steps = []
            def publish(item):
                self.assertEqual(item["core_session"], "space"); steps.append("publish")
            def wall(): steps.append("stamp"); return 100
            for missing in readiness:
                with self.subTest(missing=missing), self.assertRaises(ValueError):
                    qa.publish_matrix_prompt(run, manifest, {}, {**readiness, missing:False}, coordinator, publish, wall_ns=wall)
            self.assertEqual(steps, [])
            coordinator.validate_connect_prompt.side_effect = ValueError("baseline missing")
            with self.assertRaisesRegex(ValueError, "baseline missing"):
                qa.publish_matrix_prompt(run, manifest, {}, readiness, coordinator, publish, wall_ns=wall)
            self.assertEqual(steps, [])
            coordinator.validate_connect_prompt.side_effect = None
            result = qa.publish_matrix_prompt(run, manifest, {}, readiness, coordinator, publish, wall_ns=wall)
            self.assertEqual(steps, ["publish", "stamp"])
            self.assertEqual(result["issued_wall_ns"], 100)
            self.assertEqual(json.loads((run / "matrix-prompt-published.json").read_text()), result)
            with self.assertRaisesRegex(ValueError, "already published"):
                qa.publish_matrix_prompt(run, manifest, {}, readiness, coordinator, publish, wall_ns=wall)

    def test_matrix_prompt_publication_failure_cannot_be_retried(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); manifest = {"run_id":run.name, "case":"matrix", "host":"host", "core_session":"space"}
            ready = {key:True for key in ("ready", "calibrated", "physical_ready", "recorder_live")}
            coordinator = mock.Mock(); coordinator.validate_connect_prompt.return_value = ({"connect_authorized":True}, {})
            publish = mock.Mock(side_effect=ValueError("status write failed"))
            with self.assertRaisesRegex(ValueError, "status write failed"):
                qa.publish_matrix_prompt(run, manifest, {}, ready, coordinator, publish)
            with self.assertRaisesRegex(ValueError, "already published or attempted"):
                qa.publish_matrix_prompt(run, manifest, {}, ready, coordinator, publish)
            publish.assert_called_once()
            self.assertFalse((run / "matrix-prompt-published.json").exists())

    def test_matrix_connection_requires_calibrated_strict_order_and_exact_target(self):
        manifest = {"run_id":"run", "host":"host", "core_session":"space"}
        prompt = {"run_id":"run", "host":"host", "core_session":"space", "connect_authorized":True, "issued_wall_ns":10_000_000_000}
        clock = {"calibrated":True, "offset_ns":0, "uncertainty_ns":100_000_000}
        event = {"kind":"qa-connect-request", "run_id":"run", "host":"host", "core_session":"space", "time":10.2}
        decide = lambda rows, elapsed=0: qa.matrix_connect_decision(manifest, prompt, rows, clock, elapsed, 1000)
        self.assertEqual(decide([event])["result"], "eligible")
        shifted = {**event, "time":9.9}
        self.assertEqual(qa.matrix_connect_decision(manifest, prompt, [shifted], {**clock, "offset_ns":300_000_000}, 0, 1000)["result"], "eligible")
        with self.assertRaises(ValueError):
            qa.matrix_connect_decision(manifest, prompt, [event], {**clock, "offset_ns":-150_000_000}, 0, 1000)
        self.assertEqual(decide([])["result"], "waiting")
        self.assertEqual(decide([], 1000)["result"], "incomplete")
        for changed in ({"time":9.9}, {"time":10.05}, {"time":10.1}, {"host":"wrong"}, {"core_session":"wrong"}):
            with self.subTest(changed=changed), self.assertRaises(ValueError): decide([{**event, **changed}])
        with self.assertRaises(ValueError): decide([event, event])
        with self.assertRaises(ValueError): qa.matrix_connect_decision(manifest, prompt, [event], {**clock, "calibrated":False}, 0, 1000)

    def test_post_gate_and_matrix_stale_status_is_visible(self):
        from datetime import datetime, timedelta, timezone
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            for phase in ("physical-qa", "matrix", "incomplete"):
                for age in (0, 121):
                    with self.subTest(phase=phase, age=age):
                        stamp = datetime.now(timezone.utc) - timedelta(seconds=age)
                        (run / "run-status.json").write_text(json.dumps({"phase":phase, "updated_at":stamp.isoformat(),
                            "pane_counts":[], "returns":20, "owner_action":"wait", "failure":None}))
                        observed = qa.status(run)
                        self.assertEqual(observed["stale"], age == 121 and phase != "incomplete")
                        if observed["stale"]: self.assertIn("stale", observed["stale_detail"])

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



class PrimaryFinalizationTests(unittest.TestCase):
    def test_physical_gate_uses_pulled_inspection_and_checks_artifact_digests(self):
        import hashlib
        from unittest import mock
        for corrupt in (False, True):
            with self.subTest(corrupt=corrupt), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "synthetic-run"; run.mkdir(mode=0o700); snapshot = run / "history.jsonl"; snapshot.write_text("")
                transcript = {**synthetic_transcript(), "source":"physical"}
                inspection = {"source":"physical", "run_id":run.name, "pid":42, "device":"device", "end_sequence":10,
                              "trace_complete":True, "process_complete":True, "crash_complete":True}
                dest = run / "device-inspections" / run.name; dest.mkdir(parents=True, mode=0o700)
                (run / "device-inspections").chmod(0o700)
                artifacts, hashes = {}, {}
                for name in ("trace", "process", "crashes"):
                    path = dest / name; path.write_bytes(name.encode()); path.chmod(0o600)
                    artifacts[name] = str(path); hashes[name] = hashlib.sha256(name.encode()).hexdigest()
                if corrupt: hashes["trace"] = "0" * 64
                receipt = {**inspection, "artifacts":hashes}; qa._qa_write_once(dest / "inspection.json", receipt)
                qa._qa_write_once(dest / "coordinator-status.json", {"run_id":run.name,"complete":True,
                    "inspection":str(dest / "inspection.json"),"artifacts":artifacts})
                fake_bundle = mock.Mock(); fake_bundle.produce_candidate.return_value = {"candidate":"fake", "validator_exit":0}
                with mock.patch.object(qa, "record_primary_gate", return_value={"accepted":False}), \
                     mock.patch.object(qa, "emit_retained_device_qa", return_value=run / "synthetic-report"):
                    if corrupt:
                        with self.assertRaisesRegex(ValueError, "digest"):
                            qa.finalize_primary_evidence(run, transcript, snapshot, transcript["signed"], inspection, fake_bundle, capture, capture.atomic_json)
                        fake_bundle.produce_candidate.assert_not_called()
                    else:
                        result = qa.finalize_primary_evidence(run, transcript, snapshot, transcript["signed"], inspection, fake_bundle, capture, capture.atomic_json)
                        self.assertFalse(result["gate"]["accepted"])
                        fake_bundle.produce_candidate.assert_called_once()

    def test_physical_gate_refuses_missing_device_inspection_before_producer(self):
        from unittest import mock
        transcript = {**synthetic_transcript(), "source":"physical"}
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir(); snapshot = run / "history.jsonl"; snapshot.write_text("")
            inspection = {"source":"physical", "run_id":run.name, "pid":42, "device":"device", "end_sequence":10}
            fake_bundle = mock.Mock()
            with self.assertRaises(OSError):
                qa.finalize_primary_evidence(run, transcript, snapshot, transcript["signed"], inspection,
                                             fake_bundle, capture, capture.atomic_json)
            fake_bundle.produce_candidate.assert_not_called()
            self.assertFalse((run / "primary-inspection.json").exists())

    def test_accepted_gate_leaves_report_destination_for_completed_qa(self):
        from unittest import mock
        transcript = synthetic_transcript()
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir(); snapshot = run / "history.jsonl"; snapshot.write_text("")
            inspection = {"source":"synthetic", "run_id":run.name, "pid":42}
            fake_bundle = mock.Mock(); fake_bundle.produce_candidate.return_value = {"candidate":"synthetic", "validator_exit":0}
            with mock.patch.object(qa, "record_primary_gate", return_value={"accepted":True}):
                result = qa.finalize_primary_evidence(run, transcript, snapshot, transcript["signed"], inspection,
                                                       fake_bundle, capture, capture.atomic_json)
            self.assertIsNone(result["report"])
            self.assertFalse((run / "device-qa.md").exists())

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
    def test_scroll_confirmation_is_requested_only_after_post_gate_offsets(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        gate = {"run_id":"primary","source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,"pid":42,"launch_id":"launch","last_sequence":10}
        events = [{"kind":"post-gate-scroll","run_id":"primary","terminal_id":"t1","connection_id":3,
                   "epoch":1,"tab_id":"target","sequence":11 + index,"history_rows":100,"live_rows":40,"offset":offset}
                  for index, offset in enumerate((0, 8, 0))]
        args = ("primary",gate,None,None,None,None,None,None,{"pid":42},"device",[],{},coordinator,lambda value:value)
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            waiting = qa.next_post_gate_action(*args, scroll_state={"terminal":"t1","events":events[:-1]})
            self.assertIsNone(waiting["automatic"])
            ready = qa.next_post_gate_action(*args, scroll_state={"terminal":"t1","events":events})
            self.assertEqual(ready["automatic"], "request-scroll-confirmation")
            with self.assertRaisesRegex(ValueError, "predates"):
                qa.next_post_gate_action(*args, scroll_state={"terminal":"t1","events":[{**events[0],"sequence":10}, *events[1:]]})

    def test_synthetic_state_machine_orders_physical_actions_before_matrix_cases(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        allocation = MatrixAssemblyTests().allocation()
        gate = {"run_id":"primary","source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,"pid":42,"launch_id":"launch","last_sequence":10}
        scroll = {"run_id":"primary","physical_result":"pass"}
        inputs = {"run_id":"primary","physical_results":{"japanese":"pass","hardware_keyboard":"pass","candidate_cursor":"pass"}}
        editor = {"run_id":"primary","observed_editor_entry":True,"observed_zero_history":True,"owner_confirmed":True,"physical_result":"unverified"}
        detach = {"kind":"qa-detach","run_id":"primary","pid":42,"launch_id":"launch","sequence":11}
        reconnect = {"run_id":"primary","result":"complete","physical_result":"pending"}
        launch = {"pid":42}; device = "device-id"; cases = []
        def decide(scroll_value=None, input_value=None, editor_value=None, detach_value=None, reconnect_value=None, end=None):
            return qa.next_post_gate_action("primary",gate,scroll_value,input_value,editor_value,detach_value,reconnect_value,end,
                                            launch,device,cases,allocation,coordinator,lambda value:value)
        self.assertEqual(decide()["phase"], "pending-primary")
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            self.assertIn("touch-scroll", decide()["owner_action"])
            self.assertIn("arms the physical input", decide(scroll)["owner_action"])
            self.assertIn("prepares the live editor", decide(scroll,inputs)["owner_action"])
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
        gate = {"run_id":"primary","source":"synthetic","accepted":True,"validator_exit":0,"crash_complete":True,"pid":42,"launch_id":"launch","last_sequence":10}
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            result = qa.next_post_gate_action("primary",gate,None,None,None,None,None,None,{"pid":42},"device-id",[],allocation,coordinator,lambda value:value)
        self.assertEqual(result["phase"], "pending-primary")
        self.assertIsNone(result["automatic"])


class ControllerConfirmationTests(unittest.TestCase):
    def make_request(self, root, kind="scroll"):
        run = Path(root) / "qa-run"; run.mkdir(mode=0o700)
        gate = run / "gate-pass.json"
        gate.write_text(json.dumps({"run_id":"qa-run","source":"synthetic"})); gate.chmod(0o600)
        def synthetic_gate(document, run_id):
            if document != {"run_id":run_id,"source":"synthetic"}: raise ValueError("wrong fake gate")
            return "synthetic"
        request = qa.create_qa_request(run, kind, gate_verifier=synthetic_gate)
        return run, request

    def reply(self, run, request, **changes):
        import time
        time.sleep(0.003)
        answers = {key:True for key in qa.QA_QUESTIONS[request["kind"]]}
        reply = {"version":1,"run_id":run.name,"kind":request["kind"],"nonce":request["nonce"],
                 "source":"controller","answers":answers,"decision_path":"/controller/decision.json",
                 "decision_sha256":"a" * 64,"answered_ns":time.time_ns()}
        reply.update(changes)
        qa._qa_write_once(run / f"qa-{request['kind']}-response.json", reply)
        return reply

    def test_each_fake_response_keeps_synthetic_provenance_and_exact_fields(self):
        for kind in ("scroll", "editor", "input"):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as root:
                run, request = self.make_request(root, kind)
                self.assertEqual(request["evidence_source"], "synthetic")
                self.assertEqual(request["questions"], qa.QA_QUESTIONS[kind])
                self.reply(run, request)
                result = qa.wait_qa_response(run, kind, 5, owner_handle=request)
                self.assertEqual(result["state"], "confirmed")
                self.assertEqual(result["evidence_source"], "synthetic")
                self.assertNotIn("physical_result", result)
                self.assertEqual(result["decision_path"], "/controller/decision.json")
                self.assertEqual(result["decision_sha256"], "a" * 64)
                with self.assertRaisesRegex(ValueError, "already ended"): qa.wait_qa_response(run, kind, 5, owner_handle=request)
                with self.assertRaisesRegex(ValueError, "already started"): qa.create_qa_request(run, kind)

    def test_wrong_identity_extra_duplicate_stale_or_invalid_answers_fail_once(self):
        import os
        for case in ("nonce", "run", "kind", "source", "extra", "missing", "boolean", "stale", "old-file", "path", "hash", "duplicate"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run, request = self.make_request(root)
                changes = {}
                if case == "nonce": changes["nonce"] = "f" * 32
                elif case == "run": changes["run_id"] = "other"
                elif case == "kind": changes["kind"] = "editor"
                elif case == "source": changes["source"] = "fixture"
                elif case == "extra": changes["extra"] = True
                elif case == "missing": changes["answers"] = {}
                elif case == "boolean": changes["answers"] = {"scroll":1}
                elif case == "stale": changes["answered_ns"] = request["issued_ns"]
                elif case == "path": changes["decision_path"] = "/controller/../other"
                elif case == "hash": changes["decision_sha256"] = "x" * 64
                reply = self.reply(run, request, **changes)
                path = run / "qa-scroll-response.json"
                if case == "old-file":
                    timestamp = (run / "qa-scroll-request.json").stat().st_mtime_ns - 1
                    os.utime(path, ns=(timestamp,timestamp))
                if case == "duplicate":
                    raw = json.dumps(reply)[:-1] + ',"source":"controller"}'
                    path.write_text(raw); path.chmod(0o600)
                result = qa.wait_qa_response(run, "scroll", 5, owner_handle=request)
                self.assertEqual(result["state"], "incomplete")
                self.assertTrue(result["error"])
                self.assertIsNone(result["answers"])
                with self.assertRaisesRegex(ValueError, "already ended"): qa.wait_qa_response(run, "scroll", 5, owner_handle=request)

    def test_no_is_a_failed_item_and_timeout_never_retries(self):
        with tempfile.TemporaryDirectory() as root:
            run, request = self.make_request(root)
            self.reply(run, request, answers={"scroll":False})
            result = qa.wait_qa_response(run, "scroll", 5, owner_handle=request)
            self.assertEqual((result["state"], result["answers"]), ("failed", {"scroll":False}))
            self.assertIn("owner rejected", result["error"])
        with tempfile.TemporaryDirectory() as root:
            run, request = self.make_request(root)
            after_deadline = request["issued_mono_ns"] / 1_000_000_000 + 2
            result = qa.wait_qa_response(run, "scroll", 1, owner_handle=request, monotonic=lambda:after_deadline, sleep=lambda _value:None)
            self.assertEqual(result["state"], "incomplete")
            self.assertIn("timed out", result["error"])
            with self.assertRaisesRegex(ValueError, "already ended"): qa.wait_qa_response(run, "scroll", 1, owner_handle=request)

    def test_rewritten_request_gate_or_response_is_rejected(self):
        from unittest import mock
        for case in ("request", "gate", "seal", "request-same", "gate-same", "seal-same", "response"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run, request = self.make_request(root); self.reply(run, request)
                if case in ("request", "gate", "seal", "request-same", "gate-same", "seal-same"):
                    name = "qa-scroll-request.json" if case.startswith("request") else "qa-scroll-seal.json" if case.startswith("seal") else "gate-pass.json"
                    path = run / name
                    raw = path.read_bytes()
                    if case.endswith("-same"):
                        replacement = run / "replacement.json"; replacement.write_bytes(raw); replacement.chmod(0o600)
                        replacement.replace(path)
                    else:
                        path.write_bytes(raw + b" "); path.chmod(0o600)
                    result = qa.wait_qa_response(run, "scroll", 5, owner_handle=request)
                else:
                    read = qa._qa_read_owned; count = [0]
                    def replaced(path):
                        if path.name == "qa-scroll-response.json":
                            count[0] += 1
                            if count[0] == 2: path.write_bytes(path.read_bytes() + b" "); path.chmod(0o600)
                        return read(path)
                    with mock.patch.object(qa, "_qa_read_owned", side_effect=replaced):
                        result = qa.wait_qa_response(run, "scroll", 5, owner_handle=request)
                self.assertEqual(result["state"], "incomplete")
                self.assertIn("changed" if case != "response" else "replaced", result["error"])

    def test_default_gate_rejects_synthetic_and_unsafe_receipts(self):
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "qa-run"; run.mkdir(mode=0o700)
            gate = run / "gate-pass.json"; gate.write_text(json.dumps({"run_id":"qa-run","source":"synthetic"})); gate.chmod(0o600)
            with self.assertRaisesRegex(ValueError, "physical primary gate"):
                qa.create_qa_request(run, "scroll")
            gate.chmod(0o644)
            with self.assertRaisesRegex(ValueError, "owner-only"):
                qa.create_qa_request(run, "scroll")

    def test_failed_owner_confirmation_is_visible_in_status(self):
        from datetime import datetime, timezone
        with tempfile.TemporaryDirectory() as root:
            run, request = self.make_request(root)
            (run / "run-status.json").write_text(json.dumps({"phase":"collecting","updated_at":datetime.now(timezone.utc).isoformat(),
                                                             "pane_counts":[],"returns":20,"owner_action":"wait","failure":None}))
            self.reply(run, request, answers={"scroll":False})
            qa.wait_qa_response(run, "scroll", 5, owner_handle=request)
            displayed = qa.status(run)
            self.assertEqual(displayed["phase"], "incomplete")
            self.assertIn("owner rejected", displayed["failure"])

    def test_synthetic_answers_cannot_feed_physical_joins(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run, request = self.make_request(root)
            self.reply(run, request)
            result = qa.wait_qa_response(run, "scroll", 5, owner_handle=request)
            self.assertEqual(result["evidence_source"], "synthetic")
            with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
                with self.assertRaisesRegex(ValueError, "not a verified physical"):
                    qa.load_controller_answers(run, "scroll")


class ConfirmedQaJoinAdapterTests(unittest.TestCase):
    def test_controller_answers_reach_the_correct_join_without_persisting_a_fake_result(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "qa-run"; run.mkdir(mode=0o700)
            coordinator = mock.Mock(); bundle_adapter = mock.Mock()
            coordinator.scroll_qa_join.return_value = {"run_id":"qa-run","physical_result":"pending"}
            coordinator.input_qa_join.return_value = {"run_id":"qa-run","physical_results":{}}
            bundle_adapter.editor_qa_join.return_value = {"run_id":"qa-run","physical_result":"unverified"}
            values = {"scroll":{"scroll":False}, "input":{"japanese":True,"hardware_keyboard":True,"candidate_cursor":True}, "editor":{"editor":False}}
            with mock.patch.object(qa, "load_controller_answers", side_effect=lambda _run,kind:values[kind]), \
                 mock.patch.object(qa, "_qa_write_once") as write:
                qa.record_scroll_qa(run, "t1", [], coordinator)
                qa.record_input_qa(run, {"run_id":"qa-run"}, {"run_id":"qa-run"}, coordinator)
                editor = qa.record_editor_qa(run, {}, {}, [], bundle_adapter)
            coordinator.scroll_qa_join.assert_called_once_with("qa-run", "t1", [], False)
            self.assertEqual(coordinator.input_qa_join.call_args.args[-1], values["input"])
            self.assertFalse(bundle_adapter.editor_qa_join.call_args.args[-1]["confirmed"])
            self.assertTrue(editor["owner_rejected"])
            self.assertEqual(write.call_count, 3)
            self.assertFalse((run / "editor-qa.json").exists())

    def test_owner_editor_rejection_is_terminal_not_a_retry_prompt(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        allocation = MatrixAssemblyTests().allocation()
        gate = {"run_id":"primary","source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,"pid":42,"launch_id":"launch","last_sequence":10}
        scroll = {"run_id":"primary","physical_result":"pass"}
        inputs = {"run_id":"primary","physical_results":{"japanese":"pass","hardware_keyboard":"pass","candidate_cursor":"pass"}}
        editor = {"run_id":"primary","owner_rejected":True,"physical_result":"unverified"}
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            with self.assertRaisesRegex(ValueError, "editor confirmation failed"):
                qa.next_post_gate_action("primary",gate,scroll,inputs,editor,None,None,None,{"pid":42},"device-id",[],allocation,coordinator,lambda value:value)

    def test_lost_owner_handle_cannot_resume_a_confirmation(self):
        with tempfile.TemporaryDirectory() as root:
            helper = ControllerConfirmationTests()
            run, request = helper.make_request(root)
            helper.reply(run, request)
            result = qa.wait_qa_response(run, "scroll", 5)
            self.assertEqual(result["state"], "incomplete")
            self.assertIn("owner handle", result["error"])
            self.assertIsNone(result["answers"])


class PostGateFixtureControlTests(unittest.TestCase):
    def test_ordered_owned_controls_and_editor_return_are_encoded_exactly(self):
        from unittest import mock
        observations = [{"bytes":3,"sha256":"a"*64,"non_ascii":True}, {"bytes":2,"sha256":"b"*64,"non_ascii":False}]
        for action, phase, count, sequence, operation in (("japanese","idle",0,3,"input"),
                ("hardware","input-observed",1,4,"input"), ("editor-start","input-observed",2,5,"editor"),
                ("editor-stop","editor",2,6,"stop-editor")):
            with self.subTest(action=action), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "qa-run"; run.mkdir(mode=0o700)
                manifest = {"run_id":run.name,"case":"primary","fixture_script":"/owned/qa-run/history-fixture.py","host_exec_prefix":[]}
                spawned = {"run_id":run.name,"terminal_ids":["t1","t2","t3","t4","park"],"tab_ids":["target","parking"],"connection_id":3,"pid":42,"launch_id":"launch","sequence":1}
                fixture = {"run_id":run.name,"terminal":"t1","phase":phase,"error":None,"emitted":60000,
                           "control_dir":"/owned/qa-run/fixture-qa-run-0.control","input_observations":observations[:count],"editor_alt_entry":True}
                events = [{"kind":"tab-transition","run_id":run.name,"sequence":11,"from":"target","to":"parking","connection_id":3},
                          {"kind":"tab-transition","run_id":run.name,"sequence":12,"from":"parking","to":"target","connection_id":3},
                          {"kind":"post-gate-visible","run_id":run.name,"sequence":13,"terminal_id":"t1","tab_id":"target",
                           "blank":False,"history_rows":0,"offset":0,"connection_id":3}]
                gate = {"run_id":run.name,"source":"synthetic","pid":42,"launch_id":"launch","last_sequence":10}
                scroll = {"run_id":run.name,"terminal":"t1","physical_result":"pass"}
                input_qa = {"run_id":run.name,"terminal":"t1","physical_results":{"japanese":"pass","hardware_keyboard":"pass","candidate_cursor":"pass"}}
                def read(path):
                    obj = gate if path.name == "gate-pass.json" else scroll if path.name == "scroll-qa.json" else input_qa
                    return json.dumps(obj).encode(), (1,2,3,4)
                adapter = mock.Mock(); adapter.CaptureError = capture.CaptureError; adapter.atomic_json = capture.atomic_json
                with mock.patch.object(qa, "_qa_read_owned", side_effect=read):
                    if action == "editor-stop":
                        with self.assertRaisesRegex(ValueError, "editor return"):
                            qa.post_gate_fixture_control(run, manifest, spawned, fixture, action, events[:-1], adapter, None,
                                                         event_cursor=10, gate_verifier=lambda _gate,_run:"synthetic")
                        adapter.run_literal.assert_not_called()
                        stale = [{**events[0], "sequence":10}, *events[1:]]
                        with self.assertRaisesRegex(ValueError, "editor return"):
                            qa.post_gate_fixture_control(run, manifest, spawned, fixture, action, stale, adapter, None,
                                                         event_cursor=10, gate_verifier=lambda _gate,_run:"synthetic")
                        adapter.run_literal.assert_not_called()
                    result = qa.post_gate_fixture_control(run, manifest, spawned, fixture, action, events, adapter, None,
                                                          event_cursor=10, gate_verifier=lambda _gate,_run:"synthetic")
                    with self.assertRaisesRegex(ValueError, "already attempted"):
                        qa.post_gate_fixture_control(run, manifest, spawned, fixture, action, events, adapter, None,
                                                     event_cursor=10, gate_verifier=lambda _gate,_run:"synthetic")
                self.assertEqual(adapter.run_literal.call_count, 1)
                command = adapter.run_literal.call_args.args[1]
                self.assertEqual(command[command.index("--sequence") + 1], str(sequence))
                self.assertEqual(command[command.index("--op") + 1], operation)
                self.assertTrue(result["complete"])
                self.assertEqual(result["evidence_source"], "synthetic")
                self.assertNotIn("physical_result", result)

    def test_foreign_fixture_never_receives_a_control(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "qa-run"; run.mkdir(mode=0o700)
            manifest = {"run_id":run.name,"case":"primary","fixture_script":"/owned/qa-run/history-fixture.py","host_exec_prefix":[]}
            spawned = {"run_id":run.name,"terminal_ids":["t1","t2","t3","t4","park"],"pid":42,"launch_id":"launch","sequence":1}
            fixture = {"run_id":run.name,"terminal":"foreign","phase":"idle","error":None,"emitted":60000,
                       "control_dir":"/owned/qa-run/fixture-qa-run-0.control","input_observations":[]}
            gate = {"run_id":run.name,"source":"synthetic","pid":42,"launch_id":"launch","last_sequence":10}
            scroll = {"run_id":run.name,"terminal":"foreign","physical_result":"pass"}
            def read(path): return json.dumps(gate if path.name == "gate-pass.json" else scroll).encode(), (1,2,3,4)
            adapter = mock.Mock(); adapter.CaptureError = capture.CaptureError; adapter.atomic_json = capture.atomic_json
            with mock.patch.object(qa, "_qa_read_owned", side_effect=read):
                with self.assertRaisesRegex(ValueError, "original owned target"):
                    qa.post_gate_fixture_control(run, manifest, spawned, fixture, "japanese", [], adapter, None,
                                                 event_cursor=10, gate_verifier=lambda _gate,_run:"synthetic")
            adapter.run_literal.assert_not_called()


class PhysicalPromptReadinessTests(unittest.TestCase):
    def test_input_prompts_follow_owned_reader_readiness_and_observed_bursts(self):
        run_id = "run-1"; fixture = {"run_id":run_id,"phase":"idle","input_observations":[]}; controls = {}
        self.assertEqual(qa.next_input_action(run_id,fixture,controls)["automatic"], "start-japanese-input")
        controls["japanese"] = {"run_id":run_id,"action":"japanese","complete":True}
        self.assertIn("wait", qa.next_input_action(run_id,fixture,controls)["owner_action"])
        fixture["phase"] = "waiting-input"
        self.assertIn("Japanese composition", qa.next_input_action(run_id,fixture,controls)["owner_action"])
        fixture.update(phase="input-observed", input_observations=[{"non_ascii":True}])
        self.assertEqual(qa.next_input_action(run_id,fixture,controls)["automatic"], "start-hardware-input")
        controls["hardware"] = {"run_id":run_id,"action":"hardware","complete":True}
        fixture["phase"] = "waiting-input"
        self.assertIn("hardware-keyboard", qa.next_input_action(run_id,fixture,controls)["owner_action"])
        fixture.update(phase="input-observed", input_observations=[{"non_ascii":True},{"non_ascii":False}])
        self.assertEqual(qa.next_input_action(run_id,fixture,controls)["automatic"], "request-input-confirmation")
        with self.assertRaisesRegex(ValueError, "without its owned control"):
            qa.next_input_action(run_id,fixture,{})

    def test_editor_prompt_waits_for_real_entry_and_never_repeats_a_partial_pair(self):
        run_id = "run-1"; spawned = {"run_id":run_id,"tab_ids":["target","parking"]}
        fixture = {"run_id":run_id,"terminal":"t1","phase":"input-observed"}; controls = {}; events = []
        self.assertEqual(qa.next_editor_action(run_id,spawned,fixture,controls,events)["automatic"], "start-editor")
        controls["editor-start"] = {"run_id":run_id,"action":"editor-start","complete":True}
        fixture.update(phase="editor", editor_alt_entry=False)
        self.assertIn("wait", qa.next_editor_action(run_id,spawned,fixture,controls,events)["owner_action"])
        fixture["editor_alt_entry"] = True
        self.assertIn("parking, then target once", qa.next_editor_action(run_id,spawned,fixture,controls,events)["owner_action"])
        events.append({"kind":"tab-transition","run_id":run_id,"from":"target","to":"parking"})
        self.assertIn("select the target once", qa.next_editor_action(run_id,spawned,fixture,controls,events)["owner_action"])
        events.append({"kind":"tab-transition","run_id":run_id,"from":"parking","to":"target"})
        self.assertIn("wait for the editor return", qa.next_editor_action(run_id,spawned,fixture,controls,events)["owner_action"])
        events.append({"kind":"post-gate-visible","run_id":run_id,"terminal_id":"t1"})
        self.assertEqual(qa.next_editor_action(run_id,spawned,fixture,controls,events)["automatic"], "stop-editor")
        events.append({"kind":"tab-transition","run_id":run_id,"from":"target","to":"parking"})
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            qa.next_editor_action(run_id,spawned,fixture,controls,events)

    def test_gate_planner_delegates_to_armed_input_and_editor_states(self):
        from unittest import mock
        import history_device_coordinator as coordinator
        allocation = MatrixAssemblyTests().allocation()
        gate = {"run_id":"primary","source":"physical","accepted":True,"validator_exit":0,"crash_complete":True,"pid":42,"launch_id":"launch","last_sequence":10}
        scroll = {"run_id":"primary","physical_result":"pass"}
        inputs = {"run_id":"primary","physical_results":{"japanese":"pass","hardware_keyboard":"pass","candidate_cursor":"pass"}}
        fixture = {"run_id":"primary","terminal":"t1","phase":"idle","input_observations":[]}
        args = ("primary",gate,scroll,None,None,None,None,None,{"pid":42},"device-id",[],allocation,coordinator,lambda value:value)
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            next_input = qa.next_post_gate_action(*args, input_state={"fixture":fixture,"controls":{}})
            self.assertEqual(next_input["automatic"], "start-japanese-input")
            spawned = {"run_id":"primary","tab_ids":["target","parking"]}
            fixture["phase"] = "input-observed"
            editor_args = ("primary",gate,scroll,inputs,None,None,None,None,{"pid":42},"device-id",[],allocation,coordinator,lambda value:value)
            next_editor = qa.next_post_gate_action(*editor_args, editor_state={"spawned":spawned,"fixture":fixture,"controls":{},"events":[]})
            self.assertEqual(next_editor["automatic"], "start-editor")

    def test_synthetic_physical_wait_requires_live_owned_process_and_foreground_fixture(self):
        from unittest import mock
        for case in ("missing", "missing-heartbeat", "wrong-pid", "exited", "fixture", "background"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root) / "qa-run"; run.mkdir(mode=0o700)
                gate = run / "gate-pass.json"; gate.write_text(json.dumps({"run_id":"qa-run","source":"synthetic","pid":42})); gate.chmod(0o600)
                request = qa.create_qa_request(run, "scroll", gate_verifier=lambda _gate,_run:"physical")
                helper = ControllerConfirmationTests(); helper.reply(run, request)
                sample = {"run_id":"qa-run","pid":42,"calibrated":True,"running":True,"fixture_current":True,"backgrounded":False}
                if case == "wrong-pid": sample["pid"] = 99
                elif case == "exited": sample["running"] = False
                elif case == "fixture": sample["fixture_current"] = False
                elif case == "background": sample["backgrounded"] = True
                observe = None if case == "missing" else lambda:sample
                original_write = qa._qa_write_once
                def write_without_fake_physical_pass(path, value):
                    if value.get("state") == "confirmed": raise AssertionError("unobserved physical confirmation")
                    return original_write(path, value)
                with mock.patch.object(qa, "_physical_gate", return_value="physical"), \
                     mock.patch.object(qa, "_qa_write_once", side_effect=write_without_fake_physical_pass):
                    result = qa.wait_qa_response(run, "scroll", 5, owner_handle=request, observe=observe,
                                                 heartbeat=None if case == "missing-heartbeat" else lambda _sample:None)
                self.assertEqual(result["state"], "incomplete")
                self.assertIsNone(result["answers"])
                self.assertFalse((run / "scroll-qa.json").exists())

    def test_failed_control_is_visible_in_status(self):
        from datetime import datetime, timezone
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            (run / "run-status.json").write_text(json.dumps({"phase":"collecting","updated_at":datetime.now(timezone.utc).isoformat(),
                                                             "pane_counts":[],"returns":20,"owner_action":"wait","failure":None}))
            (run / "qa-control-japanese-status.json").write_text(json.dumps({"complete":False,"error":"owned fixture refused control"}))
            displayed = qa.status(run)
            self.assertEqual(displayed["phase"], "incomplete")
            self.assertEqual(displayed["failure"], "owned fixture refused control")


class PostGateSnapshotTests(unittest.TestCase):
    def test_synthetic_post_gate_snapshot_uses_primary_end_without_requiring_live_recorder(self):
        from unittest import mock
        transcript = synthetic_transcript(); records = transcript["records"]
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "synthetic-run"; run.mkdir(mode=0o700)
            gate = {"run_id":run.name,"source":"synthetic","pid":42,"launch_id":"synthetic-launch","last_sequence":records[-1]["sequence"]}
            path = run / "gate-pass.json"; path.write_text(json.dumps(gate)); path.chmod(0o600)
            progress = bundle.observed_gate_progress(records)
            with mock.patch.object(qa, "_physical_gate", return_value="physical"):
                result = qa.status_after_gate(run, progress, records, {"owner_action":None})
                self.assertEqual(result["phase"], "physical-qa")
                with self.assertRaisesRegex(ValueError, "primary end"):
                    qa.status_after_gate(run, progress, records[:-1], {"owner_action":None})
                bad = [*records[:-1], {**records[-1], "sequence":records[-1]["sequence"] + 1}]
                with self.assertRaisesRegex(ValueError, "primary end"):
                    qa.status_after_gate(run, progress, bad, {"owner_action":None})
            self.assertFalse((run / "run-status.json").exists())


class MatrixOwnerActionsTests(unittest.TestCase):
    def test_five_additional_host_taps_are_explicit(self):
        self.assertTrue(any("five additional taps" in item and "after trace and baseline" in item for item in qa.OWNER_ACTIONS))
