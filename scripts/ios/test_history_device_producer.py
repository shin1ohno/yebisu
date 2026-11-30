"""Physical producer tests use labelled synthetic fixtures, never device results."""

import copy
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import history_device_bundle as bundle
import history_device_capture as capture
import history_device_postgate as postgate
import history_device_producer as producer
import history_device_qa as qa
from test_history_device_bundle import synthetic_transcript


class PhysicalProducerTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.run = Path(self.temp.name) / "synthetic-run"; self.run.mkdir(mode=0o700)
        transcript = synthetic_transcript(); transcript["source"] = "physical"
        transcript["memory"].update(source="physical", calibrated=True, metric="rss")
        for item in transcript["memory"]["samples"]: item.update(source="physical", metric="rss")
        crash = transcript["crash_observations"]
        crash.update(source="physical", calibrated=True, inventory_source="physical", process_source="physical", report_source="physical")
        for item in crash["processes"] + crash["reports"]: item["source"] = "physical"
        self.transcript = transcript; self.signed = copy.deepcopy(transcript["signed"])
        build = self.run / "device-evidence/build"; build.mkdir(parents=True, mode=0o700)
        (self.run / "device-evidence").chmod(0o700)
        qa._qa_write_once(build / "build-signed.json", self.signed)
        qa._qa_write_once(self.run / "bootstrap-status.json", {"complete":True,"device":{"type":"iPad","identifier":"device"}})
        qa._qa_write_once(self.run / "manifest.json", {"run_id":self.run.name,"expected_app_sha":"a" * 40,"expected_fork_sha":"b" * 40})
        qa._qa_write_once(self.run / "device-evidence/launch-status.json", {"pid":42,"complete":True})
        self.snapshot = self.run / "history.jsonl"
        self.snapshot.write_text("".join(json.dumps(row) + "\n" for row in transcript["records"])); self.snapshot.chmod(0o600)
        self.inspection = {"source":"physical","run_id":self.run.name,"pid":42,"device":"device",
                           "end_sequence":transcript["records"][-1]["sequence"],"trace_complete":True,
                           "process_complete":True,"crash_complete":True,"raw_joins_complete":True}
        destination = self.run / "device-inspections" / self.run.name; destination.mkdir(parents=True, mode=0o700)
        (self.run / "device-inspections").chmod(0o700)
        artifacts, hashes = {}, {}
        for name in ("trace", "process", "crashes"):
            path = destination / name; path.write_bytes(name.encode()); path.chmod(0o600)
            artifacts[name] = str(path); hashes[name] = hashlib.sha256(name.encode()).hexdigest()
        receipt = {key:self.inspection[key] for key in ("run_id","pid","device","end_sequence","trace_complete","process_complete","crash_complete")}
        receipt.update(source="physical", artifacts=hashes)
        qa._qa_write_once(destination / "inspection.json", receipt)
        qa._qa_write_once(destination / "coordinator-status.json", {"run_id":self.run.name,"complete":True,
            "inspection":str(destination / "inspection.json"),"artifacts":artifacts})
        self.context = {"run":self.run,"qa":qa,"capture":capture,"postgate":postgate,"signed":self.signed,
                        "snapshot":self.snapshot,"inspection":self.inspection,"app_sha":"a" * 40,"fork_sha":"b" * 40}

    def candidate(self, transcript=None, context=None):
        return producer.physical_candidate(transcript or self.transcript, context or self.context, bundle._producer_helpers())

    def test_synthetic_reduction_matches_existing_wrapper(self):
        value = synthetic_transcript()
        self.assertEqual(producer.reduce_candidate(value, bundle._producer_helpers()), bundle.synthetic_candidate(value))

    def test_calibrated_metric_keeps_the_observed_schema_descriptor(self):
        transcript = copy.deepcopy(self.transcript); metric = "observed-schema:column:bytes"
        transcript["memory"]["metric"] = metric
        for sample in transcript["memory"]["samples"]: sample["metric"] = metric
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True), \
             mock.patch.object(producer, "verify_calibrated_device_evidence", return_value=True):
            candidate = self.candidate(transcript)
        self.assertEqual(candidate["memory"]["metric"], metric)

    def test_synthetic_source_never_reaches_physical_producer(self):
        transcript = copy.deepcopy(self.transcript); transcript["source"] = "synthetic"
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True), \
             mock.patch.object(producer, "verify_calibrated_device_evidence", return_value=True) as verify:
            with self.assertRaisesRegex(bundle.EvidenceError, "synthetic"): self.candidate(transcript)
        verify.assert_not_called()

    def test_bundle_dispatch_keeps_synthetic_source_synthetic(self):
        transcript = copy.deepcopy(self.transcript); transcript["source"] = "synthetic"
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True), \
             mock.patch.object(producer, "verify_calibrated_device_evidence", return_value=True) as verify, \
             mock.patch.object(bundle, "_producer_module", return_value=producer):
            result = bundle.produce_candidate(self.run, transcript, "a" * 40, "b" * 40, physical_context=self.context)
        self.assertEqual(result["source"], "synthetic")
        self.assertFalse(result["physical_accepted"])
        self.assertTrue((self.run / "bundle.synthetic.json").is_file())
        self.assertFalse((self.run / "bundle.physical.json").exists())
        verify.assert_not_called()

    def test_missing_physical_context_is_refused(self):
        with self.assertRaisesRegex(bundle.EvidenceError, "context"):
            producer.physical_candidate(self.transcript, {}, bundle._producer_helpers())

    def test_uncalibrated_device_and_parser_refuse_physical_output(self):
        with self.assertRaisesRegex(bundle.EvidenceError, "uncalibrated"): self.candidate()
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            with self.assertRaisesRegex(bundle.EvidenceError, "uncalibrated"): self.candidate()

    def test_physical_identity_and_provenance_refusals(self):
        changes = ("run", "pid", "build", "fork", "signed", "snapshot", "inspection", "inspection-pid", "inspection-complete",
                   "missing-inspection", "digest", "memory", "memory-calibration", "metric", "sample", "process", "crash", "report")
        for change in changes:
            with self.subTest(change=change):
                transcript, context = copy.deepcopy(self.transcript), dict(self.context)
                context["inspection"] = dict(self.inspection)
                if change == "run": transcript["records"][0]["run_id"] = "other"
                elif change == "pid": transcript["records"][0]["pid"] = 43
                elif change == "build": context["app_sha"] = "c" * 40
                elif change == "fork": context["fork_sha"] = "c" * 40
                elif change == "signed": context["signed"] = {**self.signed, "app_sha":"c" * 40}
                elif change == "snapshot": transcript["records"][1]["kind"] = "rewritten"
                elif change == "inspection": context["inspection"]["device"] = "other"
                elif change == "inspection-pid": context["inspection"]["pid"] = 43
                elif change == "inspection-complete": context["inspection"]["crash_complete"] = False
                elif change == "missing-inspection":
                    path = self.run / "device-inspections" / self.run.name / "inspection.json"
                    saved = path.read_bytes(); path.unlink()
                elif change == "digest":
                    path = self.run / "device-inspections" / self.run.name / "trace"; path.write_text("changed")
                elif change == "memory": transcript["memory"]["source"] = "synthetic"
                elif change == "memory-calibration": transcript["memory"]["calibrated"] = False
                elif change == "metric": transcript["memory"]["metric"] = "synthetic"
                elif change == "sample": transcript["memory"]["samples"][0]["source"] = "synthetic"
                elif change == "process": transcript["crash_observations"]["processes"][0]["source"] = "synthetic"
                elif change == "crash": transcript["crash_observations"]["inventory_source"] = "synthetic"
                elif change == "report": transcript["crash_observations"]["report_source"] = "synthetic"
                with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True), \
                     mock.patch.object(producer, "verify_calibrated_device_evidence", return_value=True) as verify:
                    with self.assertRaises(bundle.EvidenceError): self.candidate(transcript, context)
                verify.assert_not_called()
                if change == "digest":
                    path.write_bytes(b"trace"); path.chmod(0o600)
                if change == "missing-inspection":
                    path.write_bytes(saved); path.chmod(0o600)

    def test_validated_normalized_fixture_reaches_unchanged_cli_without_device_pass(self):
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True), \
             mock.patch.object(producer, "verify_calibrated_device_evidence", return_value=True), \
             mock.patch.object(bundle, "_producer_module", return_value=producer):
            result = bundle.produce_candidate(self.run, self.transcript, "a" * 40, "b" * 40, physical_context=self.context)
        self.assertEqual(result["validator_exit"], 0, result["stderr"])
        self.assertFalse(result["physical_accepted"])
        self.assertFalse((self.run / "gate-pass.json").exists())

    def test_uncalibrated_physical_context_produces_rejected_partial_bundle(self):
        result = bundle.produce_candidate(self.run, self.transcript, "a" * 40, "b" * 40, physical_context=self.context)
        self.assertEqual(result["validator_exit"], 1)
        self.assertIn("uncalibrated", result["failure"])
        self.assertTrue((self.run / "bundle.partial.json").is_file())
        self.assertFalse((self.run / "bundle.physical.json").exists())
        self.assertFalse(result["physical_accepted"])

    def test_actual_finalizer_rejects_uncalibrated_physical_fixture(self):
        result = qa.finalize_primary_evidence(self.run, self.transcript, self.snapshot, self.signed,
                                               self.inspection, bundle, capture, capture.atomic_json)
        self.assertEqual(result["validator_exit"], 1)
        self.assertFalse(result["gate"]["accepted"])
        self.assertTrue((self.run / "bundle.partial.json").is_file())
        self.assertTrue(Path(result["report"]).is_file())
        self.assertFalse((self.run / "gate-pass.json").exists())

    def test_synthetic_candidate_cannot_be_promoted_by_forged_physical_inspection(self):
        transcript = copy.deepcopy(self.transcript); transcript["source"] = "synthetic"
        produced = bundle.produce_candidate(self.run, transcript, "a" * 40, "b" * 40)
        self.assertEqual(produced["validator_exit"], 0)
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            gate = qa.record_primary_gate(self.run, self.run.name, 42, produced["candidate"], self.snapshot,
                                          self.signed, self.inspection, capture, capture.atomic_json)
        self.assertEqual(gate["validator_exit"], 0)
        self.assertFalse(gate["accepted"])
        self.assertIn("producer provenance", gate["failure"])
        self.assertFalse((self.run / "gate-pass.json").exists())

    def test_candidate_replacement_during_validator_fails_closed(self):
        import subprocess
        transcript = copy.deepcopy(self.transcript); transcript["source"] = "synthetic"
        produced = bundle.produce_candidate(self.run, transcript, "a" * 40, "b" * 40)
        candidate = Path(produced["candidate"]); physical = self.run / "bundle.physical.json"; candidate.rename(physical)
        produced.update(source="physical", candidate=str(physical))
        capture.atomic_json(self.run / "validator-status.json", produced)
        def runner(argv, **_kwargs):
            with physical.open("a") as stream: stream.write("\n")
            return subprocess.CompletedProcess(argv, 0, "", "")
        with mock.patch.object(qa, "PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED", True):
            gate = qa.record_primary_gate(self.run, self.run.name, 42, physical, self.snapshot, self.signed,
                                          self.inspection, capture, capture.atomic_json, runner=runner)
        self.assertFalse(gate["accepted"])
        self.assertIn("changed during validation", gate["failure"])
        self.assertFalse((self.run / "gate-pass.json").exists())


if __name__ == "__main__":
    unittest.main()
