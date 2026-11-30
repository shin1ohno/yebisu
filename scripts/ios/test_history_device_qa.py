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
                run = Path(root)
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
            run = Path(root); candidate = run / "candidate.json"; candidate.write_text("{}")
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
            run = Path(root); snapshot = run / "history.jsonl"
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
