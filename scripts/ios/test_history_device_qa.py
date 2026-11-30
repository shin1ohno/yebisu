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
