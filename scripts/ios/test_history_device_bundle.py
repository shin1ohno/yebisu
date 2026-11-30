"""Evidence joins use the app and host producer shapes, not device results."""

import copy
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

import history_device_bundle as bundle
import history_device_capture as capture
import history_device_coordinator as coordinator


def evidence():
    manifest = {"run_id": "run-1", "host": "owned-host", "case": "primary", "panes": 4, "columns": 200,
                "fixture_script": "/owned/history-fixture.py", "host_exec_prefix": ["literal-wrapper"]}
    spawned = {"kind": "fixture-spawned", "run_id": "run-1", "host": "owned-host",
               "core_id": "core-1", "connection_id": 3, "terminal_ids": ["t1", "t2", "t3", "t4", "t5"],
               "tab_ids": ["target", "parking"]}
    events = [{"kind": "attachment-ready", "run_id": "run-1", "host": "owned-host", "tab_id": "target",
               "connection_id": 3, "epoch": 0, "terminal_id": f"t{i+1}", "attachment_id": f"a{i+1}",
               "columns": 200, "request_columns": 200, "live_rows": 40, "blank": True,
               "history_rows": 0, "offset": 0} for i in range(4)]
    fixtures = [{"run_id": "run-1", "terminal": f"t{i+1}", "phase": "ready", "error": None,
                 "emitted": 0, "columns": 200, "live_rows": 40,
                 "control_dir": f"/owned/fixture-run-1-{i}.control"} for i in range(4)]
    first = {"core_id": "core-1", "pid": 10, "holder_instance": "holder", "uptime_ms": 10000}
    later = {**first, "uptime_ms": 12000}
    return manifest, spawned, events, fixtures, later, first, 2000


def replay():
    return {"kind": "initial-replay", "run_id": "run-1", "connection_id": 3, "epoch": 0,
            "panes": [{"terminal_id": f"t{i}", "request_id": i, "payload_bytes": 10}
                      for i in range(1, 5)]}


class FillGateTests(unittest.TestCase):
    def test_all_matrix_layouts_require_each_actual_blank_pane_and_pty(self):
        for panes, columns in ((1, 120), (2, 120), (4, 120), (1, 200), (2, 200)):
            with self.subTest(panes=panes, columns=columns), tempfile.TemporaryDirectory() as root:
                args = list(copy.deepcopy(evidence()))
                args[0].update(case="matrix", panes=panes, columns=columns)
                args[1]["terminal_ids"] = args[1]["terminal_ids"][:panes] + ["parking"]
                args[2] = args[2][:panes]
                args[3] = args[3][:panes]
                for row in args[2]: row.update(columns=columns, request_columns=columns)
                for row in args[3]: row["columns"] = columns
                initial = replay()
                initial["panes"] = initial["panes"][:panes]
                calls = []
                def runner(argv, **_options):
                    calls.append(argv)
                    return subprocess.CompletedProcess(argv, 0, "", "")
                bundle.send_fill_controls(root, *args, capture, runner, initial)
                self.assertEqual(len(calls), panes)
                args[2][0]["blank"] = False
                with self.assertRaises(bundle.EvidenceError):
                    bundle.fill_controls(*args, initial)
                args[2][0]["blank"] = True
                args[2].pop()
                with self.assertRaises(bundle.EvidenceError):
                    bundle.fill_controls(*args, initial)

    def test_init_uses_actual_spawned_ids_only_after_app_attachments(self):
        args = list(evidence())
        args[3] = [{"run_id": "run-1", "phase": "waiting", "error": None, "emitted": 0,
                    "control_dir": f"/owned/fixture-run-1-{index}.control"} for index in range(4)]
        calls = []
        def runner(argv, **_options):
            calls.append(argv)
            return subprocess.CompletedProcess(argv, 0, "", "")
        with tempfile.TemporaryDirectory() as root:
            bundle.send_controls(root, *args, capture, runner, phase="init")
            self.assertEqual(len(calls), 4)
            self.assertEqual([call[-1] for call in calls], ["t1", "t2", "t3", "t4"])
        args[2].pop()
        calls.clear()
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaises(bundle.EvidenceError):
                bundle.send_controls(root, *args, capture, runner, phase="init")
            self.assertFalse(calls)

    def test_all_observations_are_joined_before_the_first_control(self):
        args = evidence()
        calls = []
        def runner(argv, **_options):
            calls.append(argv)
            return subprocess.CompletedProcess(argv, 0, "", "")
        with tempfile.TemporaryDirectory() as root:
            result = bundle.send_fill_controls(root, *args, capture, runner, replay())
            self.assertEqual(len(result), 4)
            self.assertEqual(len(calls), 4)
            self.assertTrue(all(call[-2:] == ["--op", "fill"] for call in calls))
            self.assertTrue(all(Path(path).is_file() for path in result))

    def test_missing_initial_replay_never_sends_fill(self):
        calls = []
        def runner(argv, **_options):
            calls.append(argv)
            return subprocess.CompletedProcess(argv, 0, "", "")
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(bundle.EvidenceError, "initial replay"):
                bundle.send_fill_controls(root, *evidence(), capture, runner)
            self.assertEqual(calls, [])

    def test_wrong_initial_replay_never_sends_fill(self):
        for mutation in ("wrong-connection", "wrong-epoch", "missing-pane", "duplicate-request", "negative-bytes"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as root:
                initial = replay()
                if mutation == "wrong-connection": initial["connection_id"] += 1
                elif mutation == "wrong-epoch": initial["epoch"] += 1
                elif mutation == "missing-pane": initial["panes"].pop()
                elif mutation == "duplicate-request": initial["panes"][1]["request_id"] = initial["panes"][0]["request_id"]
                elif mutation == "negative-bytes": initial["panes"][0]["payload_bytes"] = -1
                calls = []
                def runner(argv, **_options):
                    calls.append(argv)
                    return subprocess.CompletedProcess(argv, 0, "", "")
                with self.assertRaises(bundle.EvidenceError):
                    bundle.send_fill_controls(root, *evidence(), capture, runner, initial)
                self.assertEqual(calls, [])

    def test_missing_or_mismatched_evidence_never_sends_fill(self):
        for mutation in ("missing-c", "missing-p", "wrong-run", "wrong-core", "wrong-size", "duplicate-id", "late-input"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as root:
                args = list(copy.deepcopy(evidence()))
                if mutation == "missing-c": args[2].pop()
                elif mutation == "missing-p": args[3].pop()
                elif mutation == "wrong-run": args[3][0]["run_id"] = "other"
                elif mutation == "wrong-core": args[4]["pid"] += 1
                elif mutation == "wrong-size": args[3][0]["live_rows"] = 41
                elif mutation == "duplicate-id": args[2][1]["attachment_id"] = args[2][0]["attachment_id"]
                elif mutation == "late-input": args[2][0]["blank"] = False
                calls = []
                def runner(argv, **_options):
                    calls.append(argv)
                    return subprocess.CompletedProcess(argv, 0, "", "")
                with self.assertRaises(bundle.EvidenceError):
                    bundle.send_fill_controls(root, *args, capture, runner, replay())
                self.assertEqual(calls, [])
                self.assertFalse(json.loads((Path(root) / "fill-status.json").read_text())["complete"])


def synthetic_transcript():
    """Fabricated receipt shapes, not a physical device result."""
    run_id, pid, launch = "synthetic-run", 42, "synthetic-launch"
    ids = ["t1", "t2", "t3", "t4"]
    records = []
    clock = 0.0
    def emit(kind, at=None, **values):
        nonlocal clock
        clock = clock + 0.001 if at is None else float(at)
        records.append({"kind": kind, "run_id": run_id, "pid": pid, "launch_id": launch,
                        "sequence": len(records) + 1, "monotonic_time": clock, **values})
    identity = {"bundle_id": "com.shin1ohno.yebisu", "app_sha": "a" * 40,
                "fork_revision": "b" * 40, "target": "aarch64-apple-ios"}
    emit("run-start", history_attached=False, cell_bytes=24, row_bytes=32, host="synthetic-host",
         architecture="aarch64", pointer_bits=64, identity=identity)
    emit("fixture-spawned", at=3.01, host="synthetic-host", core_id="synthetic-core", connection_id=1,
         terminal_ids=ids + ["t5"], tab_ids=["target", "parking"])
    attempts = []
    def wire(panes, close_previous=False):
        if close_previous:
            for item in attempts: item["closed"] = True
        for pane in panes:
            attempts.append({"terminal_id": pane["terminal_id"], "request_id": pane["request_id"],
                             "channel": pane["request_id"], "history": 10_000, "columns": 200, "rows": 40,
                             "inbound_payload": pane["payload_bytes"], "inbound_wire": pane["payload_bytes"] + 9,
                             "outbound_wire": 0, "closed": False, "refused": False})
        return {"inbound_wire": sum(row["inbound_wire"] for row in attempts), "outbound_wire": 0,
                "other_wire": 0, "incomplete": False, "attempts": copy.deepcopy(attempts)}
    initial_panes = [{"terminal_id": terminal, "request_id": i + 1, "payload_bytes": 10}
                     for i, terminal in enumerate(ids)]
    emit("initial-replay", connection_id=1, epoch=0, panes=initial_panes, wire=wire(initial_panes))
    for terminal in ids:
        emit("attachment-ready", connection_id=1, epoch=0, terminal_id=terminal, blank=True,
             history_rows=0, offset=0, columns=200, live_rows=40)
    for terminal in ids:
        emit("pane-census", connection_id=1, return_index=0, terminal_id=terminal,
             history_rows=50_000, columns=200, live_rows=40, oldest_seen=f"{terminal}:0009960",
             newest_seen=f"{terminal}:0059999", contiguous=True, duplicates=0)
    emit("interval-start", at=4, connection_id=1, return_index=0)
    for item in attempts:
        item["inbound_payload"] = 1_000
        item["inbound_wire"] = 1_018
    fill_panes = [{"terminal_id": item["terminal_id"], "request_id": item["request_id"],
                   "payload_bytes": item["inbound_payload"]} for item in attempts]
    fill_wire = {"inbound_wire": sum(row["inbound_wire"] for row in attempts), "outbound_wire": 0,
                 "other_wire": 0, "incomplete": False, "attempts": copy.deepcopy(attempts)}
    emit("interval-complete", at=7, connection_id=1, return_index=0, panes=fill_panes, wire=fill_wire)
    for number in range(1, 21):
        emit("tab-transition", connection_id=1, **{"from": "target", "to": "parking"})
        emit("tab-transition", connection_id=1, **{"from": "parking", "to": "target"})
        for terminal in ids:
            emit("pane-census", connection_id=1, return_index=number, terminal_id=terminal,
                 history_rows=10_000, columns=200, live_rows=40, oldest_seen=f"{terminal}:0049960",
                 newest_seen=f"{terminal}:0059999", contiguous=True, duplicates=0)
        emit("interval-start", at=(number + 1) * 4, connection_id=1, return_index=number)
        panes = [{"terminal_id": terminal, "request_id": 4 + (number - 1) * 4 + i + 1,
                  "payload_bytes": 100} for i, terminal in enumerate(ids)]
        emit("interval-complete", at=(number + 1) * 4 + 3, connection_id=1, return_index=number,
             panes=panes, wire=wire(panes, close_previous=True))
    emit("run-end", connection_id=1, completed_returns=20)
    fixtures = [{"run_id": run_id, "terminal": terminal, "phase": "idle", "error": None,
                 "emitted": 60_000, "first": 0, "last": 59_999, "columns": 200, "live_rows": 40}
                for terminal in ids]
    windows = [{"index": index, "start": index * 4, "end": index * 4 + 3} for index in range(22)]
    samples = [{"pid": pid, "metric": "synthetic", "unit": "bytes", "time": time,
                "bytes": 300_000_000 if index == 0 else 400_000_000}
               for index, window in enumerate(windows) for time in (window["start"], window["end"])]
    transcript = {"source": "synthetic", "records": records, "fixtures": fixtures, "signed": dict(identity),
            "device": {"kind": "physical", "name": "synthetic", "model": "synthetic", "os": "synthetic"},
            "host": {"name": "synthetic-host", "history_mb": 50.0, "config_path": "/synthetic/config",
                     "config_sha256": "c" * 64, "effective": True, "pid": 7,
                     "process_start_ticks": "1234", "history_line": "history_mb = 50.0"},
            "host_config_after": {"config_path": "/synthetic/config", "config_sha256": "c" * 64,
                                  "effective": True, "pid": 7, "process_start_ticks": "1234", "history_mb": 50.0},
            "core_samples": [{"phase": phase, "complete": True, "hello_verified": i > 1,
                              "monotonic_start_ms": i * 1000, "monotonic_end_ms": i * 1000 + 1,
                              "identity": {"core_id": "synthetic-core", "pid": 7,
                                           "holder_instance": "synthetic-holder", "uptime_ms": 1000 + i * 1000,
                                           "started_ms": 5000}}
                             for i, phase in enumerate(("preflight", "before-attach", "after-fill", "after-returns"))],
            "memory": {"metric": "synthetic", "tool": "synthetic", "maximum_gap": 3,
                       "windows": windows, "samples": samples},
            "crash_observations": {"inventory_complete": True, "reports_complete": True, "executable": "Yebisu",
                                   "before": ["old-report"], "after": ["old-report"], "before_time": 0, "after_time": 90, "reports": [],
                                   "processes": [{"pid": pid, "bundle_id": "com.shin1ohno.yebisu", "executable": "Yebisu",
                                                  "time": time, "running": True} for time in range(0, 91, 10)]}}


    before = transcript["core_samples"][1]
    raw = json.dumps(before, sort_keys=True) + "\n"
    expected = {key:before["identity"][key] for key in ("core_id", "pid", "holder_instance")}
    digest = hashlib.sha256(raw.encode("utf-8")).hexdigest()
    transcript.update(expected_host_core=expected, core_before_raw=raw,
        connect_prompt={"run_id":run_id,"issued_mono_ms":1100,"before_sha256":digest,
                        "expected_host_core":expected,"connect_authorized":True},
        core_hello_join={"run_id":run_id,"core_id":"synthetic-core","spawn_sequence":2,
                         "before_sha256":digest,"joined_mono_ms":1500,"verified":True})
    return transcript


def validator(candidate, directory):
    path = Path(directory) / "bundle.synthetic.json"
    path.write_text(json.dumps(candidate))
    check = Path(__file__).with_name("history-check.py")
    import sys
    return subprocess.run([sys.executable, "-I", "-B", str(check), str(path), "--app-sha", "a" * 40,
                           "--fork-sha", "b" * 40], capture_output=True, text=True, timeout=30)


class SyntheticProducerTests(unittest.TestCase):
    def test_editor_join_requires_entry_return_zero_history_and_keeps_mode_unverified(self):
        fixture = {"run_id":"run-1", "terminal":"t1", "phase":"editor-stopped", "editor_pid":42,
                   "editor":"/usr/bin/vi", "editor_alt_entry":True, "editor_alt_entry_hex":"1b5b3f3130343968"}
        spawned = {"run_id":"run-1", "launch_id":"launch-1", "terminal_ids":["t1","parking"],
                   "tab_ids":["target","parking"]}
        common = {"run_id":"run-1", "launch_id":"launch-1", "connection_id":5}
        events = [{**common,"kind":"tab-transition","sequence":10,"from":"target","to":"parking"},
                  {**common,"kind":"tab-transition","sequence":11,"from":"parking","to":"target"},
                  {**common,"kind":"post-gate-visible","sequence":12,"terminal_id":"t1","tab_id":"target",
                   "blank":False,"history_rows":0,"offset":0}]
        result = bundle.editor_qa_join("run-1", fixture, spawned, events, None)
        self.assertFalse(result["owner_confirmed"])
        self.assertEqual(result["run_id"], "run-1")
        self.assertEqual(result["physical_result"], "unverified")
        self.assertIn("not observable at the pinned revision", result["emulator_alt_mode"])
        confirmation = {"run_id":"run-1", "source":"controller", "confirmed":True}
        self.assertTrue(bundle.editor_qa_join("run-1", fixture, spawned, events, confirmation)["owner_confirmed"])
        for mutation in ("no-entry", "wrong-pane", "history", "extra-click", "mixed-connection"):
            with self.subTest(mutation=mutation):
                bad_fixture, bad_events = copy.deepcopy(fixture), copy.deepcopy(events)
                if mutation == "no-entry": bad_fixture["editor_alt_entry"] = False
                elif mutation == "wrong-pane": bad_fixture["terminal"] = "other"
                elif mutation == "history": bad_events[-1]["history_rows"] = 1
                elif mutation == "extra-click":
                    bad_events[1]["sequence"] += 1
                    bad_events[2]["sequence"] += 1
                    bad_events.insert(1, {**bad_events[0], "sequence":11})
                elif mutation == "mixed-connection": bad_events[-1]["connection_id"] = 6
                with self.assertRaises(bundle.EvidenceError):
                    bundle.editor_qa_join("run-1", bad_fixture, spawned, bad_events, confirmation)

    def test_wire_validation_uses_measured_matrix_width(self):
        records = synthetic_transcript()["records"]
        interval = copy.deepcopy(next(row for row in records if row.get("kind") == "interval-complete"))
        ids = sorted(item["terminal_id"] for item in interval["panes"])
        for attempt in interval["wire"]["attempts"]:
            if attempt["terminal_id"] in ids:
                attempt["columns"] = 120
        self.assertTrue(bundle.observed_wire_ok(interval, ids, 120))
        self.assertFalse(bundle.observed_wire_ok(interval, ids, 200))

    def test_reconnect_join_requires_gate_identity_tail_and_cleanup(self):
        raw = synthetic_transcript(); records = raw["records"]
        spawned = next(row for row in records if row["kind"] == "fixture-spawned")
        first = copy.deepcopy(next(row for row in records if row["kind"] == "initial-replay"))
        group = [copy.deepcopy(row) for row in records if row["kind"] == "pane-census" and row["return_index"] == 1]
        initial = {**first, "kind":"reconnect-initial-replay", "connection_id":2, "epoch":0}
        interval = {**copy.deepcopy(initial), "kind":"reconnect-interval-complete", "return_index":1}
        base = {"run_id":spawned["run_id"], "pid":spawned["pid"], "launch_id":spawned["launch_id"]}
        events = [{**base, "kind":"qa-detach"},
                  {**base, "kind":"reconnect-start", "host":spawned["host"], "core_id":spawned["core_id"], "connection_id":2}, initial]
        events += [{**row, "kind":"reconnect-pane-census", "connection_id":2, "epoch":0} for row in group]
        events += [interval, {**base, "kind":"reconnect-end", "connection_id":2, "epoch":0, "completed_returns":1}]
        for sequence, row in enumerate(events, 201): row["sequence"] = sequence
        gate = {"run_id":spawned["run_id"], "pid":spawned["pid"], "launch_id":spawned["launch_id"], "validator_exit":0, "crash_complete":True, "accepted":True, "last_sequence":200}
        cleanup = {"run_id":spawned["run_id"], "complete":True}
        def join(g=gate, e=events, c=cleanup, f=raw["fixtures"]):
            return coordinator.reconnect_qa_join(g, spawned, e, f, c, bundle.observed_wire_ok, bundle.wire_continuous)
        self.assertEqual(join()["result"], "complete")
        self.assertEqual(join()["physical_result"], "pending")
        self.assertEqual(join(g={**gate, "validator_exit":1})["result"], "not run")
        self.assertEqual(join(g={**gate, "pid":43})["result"], "not run")
        self.assertEqual(join(g={**gate, "launch_id":"other"})["result"], "not run")
        expired = copy.deepcopy(raw["fixtures"]); expired[0].update(phase="failed", error="fixture lifetime expired")
        with self.assertRaisesRegex(ValueError, "post-gate fixture failed"):
            join(f=expired)
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            (run / "run-status.json").write_text(json.dumps({"phase":"returning"}))
            result = coordinator.record_reconnect_qa(run, gate, spawned, events, expired, cleanup,
                                                      bundle.observed_wire_ok, bundle.wire_continuous, capture.atomic_json)
            self.assertEqual(result["result"], "incomplete")
            status = json.loads((run / "run-status.json").read_text())
            self.assertEqual(status["phase"], "incomplete")
            self.assertIn("fixture lifetime expired", status["failure"])
        for mutation in ("connection", "core", "marker", "wire", "cleanup", "process"):
            bad = copy.deepcopy(events); clean = dict(cleanup)
            if mutation == "connection": bad[1]["connection_id"] = spawned["connection_id"]
            elif mutation == "core": bad[1]["core_id"] = "wrong"
            elif mutation == "marker": bad[3]["oldest_seen"] = "wrong"
            elif mutation == "wire": bad[-2]["wire"]["incomplete"] = True
            elif mutation == "cleanup": clean["complete"] = False
            else: bad[-1]["pid"] = 999
            with self.subTest(mutation=mutation), self.assertRaises(ValueError): join(e=bad, c=clean)

    def test_status_counts_only_complete_four_pane_intervals(self):
        records = synthetic_transcript()["records"]
        completed = bundle.observed_gate_progress(records)
        self.assertTrue(completed["fill_complete"])
        self.assertEqual(completed["returns"], 20)
        self.assertEqual([row["history_rows"] for row in completed["pane_counts"]], [10000] * 4)
        first = next(i for i, row in enumerate(records) if row.get("kind") == "interval-complete")
        fill = bundle.observed_gate_progress(records[:first + 1])
        self.assertEqual(fill["returns"], 0)
        self.assertEqual([row["history_rows"] for row in fill["pane_counts"]], [50000] * 4)
        damaged = copy.deepcopy(records[:first + 1])
        target = next(i for i, row in enumerate(damaged) if row.get("kind") == "pane-census")
        damaged.pop(target)
        with self.assertRaisesRegex(bundle.EvidenceError, "missing one or more pane"):
            bundle.observed_gate_progress(damaged)
        malformed = copy.deepcopy(records[:first + 1])
        next(row for row in malformed if row.get("kind") == "pane-census")["terminal_id"] = []
        with self.assertRaisesRegex(bundle.EvidenceError, "pane census"):
            bundle.observed_gate_progress(malformed)
        wrong_marker = copy.deepcopy(records[:first + 1])
        next(row for row in wrong_marker if row.get("kind") == "pane-census")["oldest_seen"] = "wrong"
        with self.assertRaisesRegex(bundle.EvidenceError, "endpoints mismatch"):
            bundle.observed_gate_progress(wrong_marker)
        incomplete_wire = copy.deepcopy(records[:first + 1])
        next(row for row in incomplete_wire if row.get("kind") == "interval-complete")["wire"]["incomplete"] = True
        with self.assertRaisesRegex(bundle.EvidenceError, "transport evidence"):
            bundle.observed_gate_progress(incomplete_wire)
        first_return = next(i for i, row in enumerate(records) if row.get("kind") == "interval-complete" and row.get("return_index") == 1)
        for mutation in ("missing-transition", "extra-transition", "wrong-connection"):
            broken = copy.deepcopy(records[:first_return + 1])
            transitions = [row for row in broken if row.get("kind") == "tab-transition"]
            if mutation == "missing-transition": broken.remove(transitions[0])
            elif mutation == "extra-transition": broken.insert(broken.index(transitions[1]), copy.deepcopy(transitions[0]))
            else: transitions[0]["connection_id"] = -1
            with self.subTest(mutation=mutation), self.assertRaises(bundle.EvidenceError):
                bundle.observed_gate_progress(broken)
        premature = copy.deepcopy(records[:first + 1])
        census = next(row for row in premature if row.get("kind") == "pane-census")
        premature.remove(census)
        premature.insert(1, census)
        with self.assertRaisesRegex(bundle.EvidenceError, "precedes fixture"):
            bundle.observed_gate_progress(premature)

    def test_planned_end_after_inspection_is_not_a_crash(self):
        raw = synthetic_transcript()
        evidence = raw["crash_observations"]
        evidence["planned_end"] = {"pid":42, "reason":"post-inspection case transition", "time":95,
                                   "exit_observed":True}
        evidence["processes"].append({"pid":42, "bundle_id":"com.shin1ohno.yebisu", "executable":"Yebisu",
                                      "time":100, "running":False})
        result = bundle.synthetic_crash(evidence, raw["records"][0], raw["records"])
        self.assertFalse(result["terminated"])
        evidence["planned_end"]["time"] = 80
        with self.assertRaisesRegex(bundle.EvidenceError, "precedes inspection"):
            bundle.synthetic_crash(evidence, raw["records"][0], raw["records"])

    def test_producer_runs_real_cli_and_never_marks_synthetic_as_physical(self):
        with tempfile.TemporaryDirectory() as root:
            status = bundle.produce_candidate(root, synthetic_transcript(), "a" * 40, "b" * 40)
            self.assertEqual(status["validator_exit"], 0, status["stderr"])
            self.assertFalse(status["physical_accepted"])
            self.assertTrue((Path(root) / "bundle.synthetic.json").is_file())
            self.assertFalse((Path(root) / "bundle.json").exists())
            self.assertEqual(json.loads((Path(root) / "validator-status.json").read_text()), status)
            with self.assertRaisesRegex(bundle.EvidenceError, "reuse"):
                bundle.produce_candidate(root, synthetic_transcript(), "a" * 40, "b" * 40)
        raw = synthetic_transcript()
        raw["source"] = "physical"
        with tempfile.TemporaryDirectory() as root:
            status = bundle.produce_candidate(root, raw, "a" * 40, "b" * 40)
            self.assertEqual(status["validator_exit"], 1)
            self.assertIn("not calibrated", status["failure"])
            self.assertFalse(status["physical_accepted"])
            self.assertTrue((Path(root) / "bundle.partial.json").is_file())

    def test_complete_transcript_produces_validator_accepted_synthetic_candidate(self):
        candidate = bundle.synthetic_candidate(synthetic_transcript())
        with tempfile.TemporaryDirectory() as root:
            result = validator(candidate, root)
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(candidate["transfer"]["attaches"], 84)
        self.assertEqual(len(candidate["returns"]), 20)
        self.assertEqual(candidate["fill"]["panes"][0]["oldest_expected"], "t1:0009960")

    def test_raw_failures_produce_candidates_the_real_cli_rejects(self):
        for mutation, reason in [("missing-pane", "fill.panes"), ("wrong-marker", "oldest_seen"),
                                 ("nineteen", "fewer than 20"), ("missing-crash", "missing crash"),
                                 ("over-cap", "grew by"), ("zero-data", "transfer_bytes"),
                                 ("missing-memory", "fill.memory_bytes"), ("mixed-unit", "fill.memory_bytes"),
                                 ("wrong-size", "not measured full"), ("wrong-columns", "columns"), ("duplicate-pane", "same terminal twice"),
                                 ("fill-detach", "connection_kept"), ("return-spread", "spread"),
                                 ("missing-fill", "missing fill"), ("hidden-gap", "contiguous"),
                                 ("replay-short", "history_rows"), ("unlike-returns", "like for like"),
                                 ("duplicate-click", "markers_ok"), ("missing-bytes", "transfer_bytes"),
                                 ("terminated", "terminated"), ("jetsam", "jetsam"), ("crash", "crash report"),
                                 ("hidden-duplicate", "marker was replayed twice"), ("mixed-metric", "fill.memory_bytes"),
                                 ("wrong-pid", "fill.memory_bytes"), ("missing-size", "fill.memory_bytes"),
                                 ("slow-growth", "kept growing"), ("early-high-growth", "kept growing"),
                                 ("wrong-app", "app.git_sha"), ("wrong-fork", "fork.revision"),
                                 ("simulator", "device.kind"), ("core-restart", "missing device"),
                                 ("decoder-incomplete", "markers_ok"), ("fallback", "markers_ok"),
                                 ("process-gap", "missing crash"), ("unknown-report", "missing crash")]:
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as root:
                raw = synthetic_transcript()
                if mutation == "missing-pane":
                    row = next(row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0)
                    raw["records"].remove(row)
                elif mutation == "wrong-marker":
                    row = next(row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0)
                    row["oldest_seen"] = "bad"
                elif mutation == "nineteen":
                    first = next(i for i, row in enumerate(raw["records"]) if row.get("return_index") == 20)
                    raw["records"] = raw["records"][:first]
                    raw["memory"]["windows"] = raw["memory"]["windows"][:-1]
                    raw["memory"]["samples"] = raw["memory"]["samples"][:-2]
                elif mutation == "missing-crash": raw["crash_observations"]["reports_complete"] = False
                elif mutation == "over-cap": raw["memory"]["samples"][-1]["bytes"] = 300_000_000 + 1_073_741_825
                elif mutation == "zero-data":
                    row = next(row for row in raw["records"] if row["kind"] == "interval-complete" and row["return_index"] == 1)
                    for pane in row["panes"]: pane["payload_bytes"] = 0
                elif mutation == "missing-memory":
                    raw["memory"]["samples"] = [row for row in raw["memory"]["samples"] if row["time"] not in (4, 7)]
                elif mutation == "mixed-unit": raw["memory"]["samples"][2]["unit"] = "KiB"
                elif mutation == "wrong-columns":
                    row = next(row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0)
                    row["columns"] = 199
                elif mutation == "wrong-size":
                    row = next(row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0)
                    row["history_rows"] = 49_999
                elif mutation == "duplicate-pane":
                    rows = [row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0]
                    rows[1]["terminal_id"] = rows[0]["terminal_id"]
                    rows[1]["oldest_seen"] = rows[0]["oldest_seen"]
                    rows[1]["newest_seen"] = rows[0]["newest_seen"]
                elif mutation == "fill-detach":
                    row = next(row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0)
                    row["connection_id"] = 2
                elif mutation == "return-spread":
                    raw["memory"]["samples"][20]["bytes"] = 400_000_000 + 16_777_217
                elif mutation == "missing-fill":
                    row = next(row for row in raw["records"] if row["kind"] == "interval-complete" and row["return_index"] == 0)
                    raw["records"].remove(row)
                elif mutation == "hidden-gap":
                    row = next(row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0 and row["terminal_id"] == "t4")
                    row["contiguous"] = False
                elif mutation in ("replay-short", "unlike-returns"):
                    rows = [row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 1]
                    for row in rows:
                        row["history_rows"] = 9_999 if mutation == "replay-short" else 10_001
                elif mutation == "duplicate-click":
                    index = next(i for i, row in enumerate(raw["records"]) if row["kind"] == "tab-transition")
                    duplicate = dict(raw["records"][index])
                    duplicate["monotonic_time"] -= .0005
                    raw["records"].insert(index, duplicate)
                elif mutation == "missing-bytes":
                    row = next(row for row in raw["records"] if row["kind"] == "interval-complete" and row["return_index"] == 1)
                    row["panes"].pop()
                elif mutation == "terminated": raw["crash_observations"]["processes"][3]["running"] = False
                elif mutation == "jetsam":
                    raw["crash_observations"]["after"].append("new-jetsam")
                    raw["crash_observations"]["reports"].append({"id":"new-jetsam", "kind":"jetsam",
                        "time":50, "involved":[{"pid":42,"executable":"Yebisu"}]})
                elif mutation == "crash":
                    raw["crash_observations"]["after"].append("new-crash")
                    raw["crash_observations"]["reports"].append({"id":"new-crash", "kind":"crash", "pid":42, "executable":"Yebisu", "time":50})
                elif mutation == "hidden-duplicate":
                    row = next(row for row in raw["records"] if row["kind"] == "pane-census" and row["return_index"] == 0 and row["terminal_id"] == "t4")
                    row["duplicates"] = 1
                elif mutation == "mixed-metric": raw["memory"]["samples"][2]["metric"] = "other"
                elif mutation == "wrong-pid": raw["memory"]["samples"][2]["pid"] = 999
                elif mutation == "missing-size": del raw["records"][0]["cell_bytes"]
                elif mutation in ("slow-growth", "early-high-growth"):
                    for row in raw["memory"]["samples"]:
                        index = int(row["time"] // 4)
                        if index >= 2:
                            row["bytes"] = (500_000_000 if mutation == "early-high-growth" else 400_000_000) + (index - 2) * 3 * 1024 * 1024
                elif mutation == "wrong-app":
                    raw["records"][0]["identity"]["app_sha"] = "c" * 40
                    raw["signed"]["app_sha"] = "c" * 40
                elif mutation == "wrong-fork":
                    raw["records"][0]["identity"]["fork_revision"] = "c" * 40
                    raw["signed"]["fork_revision"] = "c" * 40
                elif mutation == "simulator": raw["device"]["kind"] = "simulator"
                elif mutation == "core-restart": raw["core_samples"][-1]["identity"]["pid"] += 1
                elif mutation == "decoder-incomplete":
                    row = next(row for row in raw["records"] if row["kind"] == "interval-complete" and row["return_index"] == 1)
                    row["wire"]["incomplete"] = True
                elif mutation == "fallback":
                    row = next(row for row in raw["records"] if row["kind"] == "interval-complete" and row["return_index"] == 1)
                    row["wire"]["attempts"][-1]["history"] = 0
                elif mutation == "process-gap": raw["crash_observations"]["processes"].pop(3)
                elif mutation == "unknown-report":
                    raw["crash_observations"]["after"].append("unknown")
                    raw["crash_observations"]["reports"].append({"id":"unknown", "kind":"unknown", "time":50})
                for index, row in enumerate(raw["records"], 1): row["sequence"] = index
                status = bundle.produce_candidate(root, raw, "a" * 40, "b" * 40)
                self.assertEqual(status["validator_exit"], 1, status["stdout"])
                self.assertIn(reason, status["stderr"])
                self.assertFalse(status["physical_accepted"])
                self.assertTrue(Path(status["candidate"]).is_file())

    def test_unrelated_new_crash_does_not_count_as_target_crash(self):
        raw = synthetic_transcript()
        raw["crash_observations"]["after"].append("unrelated")
        raw["crash_observations"]["reports"].append({"id":"unrelated", "kind":"crash", "pid":999,
                                                       "executable":"Other", "time":50})
        with tempfile.TemporaryDirectory() as root:
            status = bundle.produce_candidate(root, raw, "a" * 40, "b" * 40)
            self.assertEqual(status["validator_exit"], 0, status["stderr"])
            self.assertFalse(status["physical_accepted"])

    def test_exact_one_gib_growth_is_accepted_from_raw_samples(self):
        raw = synthetic_transcript()
        for row in raw["memory"]["samples"]:
            if row["time"] >= 8:
                row["bytes"] = 300_000_000 + 1_073_741_824
        with tempfile.TemporaryDirectory() as root:
            result = validator(bundle.synthetic_candidate(raw), root)
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_physical_and_truncated_sources_are_not_accepted(self):
        raw = synthetic_transcript()
        raw["source"] = "physical"
        with self.assertRaisesRegex(bundle.EvidenceError, "not calibrated"):
            bundle.synthetic_candidate(raw)
        raw["source"] = "synthetic"
        raw["records"][2]["sequence"] = 999
        with self.assertRaisesRegex(bundle.EvidenceError, "sequence"):
            bundle.synthetic_candidate(raw)


class ListenerCleanupEvidenceTests(unittest.TestCase):
    def test_receiving_host_must_observe_both_owned_pids_absent(self):
        import history_device_recorder as recorder
        from unittest import mock
        for live in ([], [17], [18], [99]):
            with self.subTest(live=live), tempfile.TemporaryDirectory() as root:
                calls = []
                def read(_prefix, command, *_args, **_kwargs):
                    calls.append(command)
                    return json.dumps(live)
                with mock.patch.object(recorder, "run_literal", side_effect=read):
                    if live:
                        with self.assertRaises(recorder.CaptureError):
                            recorder.verify_listener_stopped(Path(root), {"device_exec_prefix":[]},
                                                             {"supervisor_pid":17,"listener_pid":18}, None, lambda _:None)
                    else:
                        recorder.verify_listener_stopped(Path(root), {"device_exec_prefix":[]},
                                                         {"supervisor_pid":17,"listener_pid":18}, None, lambda _:None)
                self.assertTrue(calls)
                self.assertTrue(all(command[-2:] == ["17", "18"] for command in calls))
                self.assertTrue(all("os.kill(pid,0)" in command[4] for command in calls))


class OwnerGateProgressTests(unittest.TestCase):
    def test_prompts_follow_validated_intervals_and_never_skip_a_return(self):
        transcript = synthetic_transcript()
        records = transcript["records"]
        ends = [row["sequence"] for row in records if row.get("kind") == "interval-complete"]
        state = {"returns":0}
        ready = {"ready":True, "calibrated":True, "physical_ready":True, "recorder_live":True, "preconnect_authorized":True}
        for expected, end in enumerate(ends):
            progress = bundle.observed_gate_progress(records[:end])
            state = coordinator.gate_owner_status(state, progress, ready, "now")
            self.assertEqual(state["returns"], expected)
            if expected < 20:
                self.assertEqual(state["prompted_return"], expected + 1)
                self.assertIn(f"{expected + 1}/20", state["owner_action"])
            else:
                self.assertEqual(state["phase"], "collecting")
        fill = bundle.observed_gate_progress(records[:ends[0]])
        initial = coordinator.gate_owner_status({"returns":0}, fill, ready, "now")
        skipped = bundle.observed_gate_progress(records[:ends[2]])
        with self.assertRaisesRegex(ValueError, "without its prior owner prompt"):
            coordinator.gate_owner_status(initial, skipped, ready, "now")

    def test_uncalibrated_trace_never_produces_a_connect_or_return_prompt(self):
        records = synthetic_transcript()["records"]
        end = next(row["sequence"] for row in records if row.get("kind") == "interval-complete")
        progress = bundle.observed_gate_progress(records[:end])
        state = coordinator.gate_owner_status({"returns":0}, progress,
                    {"ready":True, "calibrated":False, "physical_ready":False}, "now")
        self.assertNotIn("prompted_return", state)
        self.assertNotIn("select parking", state["owner_action"])

    def test_each_prompt_requires_fresh_matching_live_recorder(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            run = Path(root)
            start = {"complete":True,"address":"mini/t1","pid":12,"argv":["xctrace"]}
            (run / "main-recorder-start.json").write_text(json.dumps(start))
            allocation = {"device_status_prefix":["hc","get","--json"]}
            ready = {"ready":True,"calibrated":True,"physical_ready":True,"recorder_created_ns":7_000_000}
            detail = {"address":"mini/t1","pid":12,"argv":["xctrace"],"state":"live","created_ms":7}
            for field, value in ((None, None), ("state", "finished"), ("pid", 99), ("created_ms", 8)):
                changed = dict(detail)
                if field: changed[field] = value
                adapter = mock.Mock(); adapter.run_literal.return_value = json.dumps(changed)
                if field:
                    with self.assertRaisesRegex(ValueError, "recorder is not live"):
                        coordinator.probe_gate_recorder(run, run, allocation, ready, adapter)
                else:
                    result = coordinator.probe_gate_recorder(run, run, allocation, ready, adapter)
                    self.assertTrue(result["recorder_live"])
                    self.assertFalse(result["preconnect_authorized"])
                adapter.run_literal.assert_called_once()

    def test_spawned_fixture_changes_connect_prompt_to_wait(self):
        rows = synthetic_transcript()["records"]
        spawned = next(row["sequence"] for row in rows if row.get("kind") == "fixture-spawned")
        ready = {"ready":True,"calibrated":True,"physical_ready":True,"recorder_live":True,"preconnect_authorized":True}
        before = coordinator.gate_owner_status({"returns":0}, bundle.observed_gate_progress(rows[:spawned-1]), ready, "now")
        after = coordinator.gate_owner_status(before, bundle.observed_gate_progress(rows[:spawned]), ready, "now")
        self.assertIn("connect", before["owner_action"])
        self.assertEqual(after["owner_action"], "wait for the fill")


class PrimaryCollectionLoopTests(unittest.TestCase):
    def test_bounded_loop_retains_end_or_incomplete_status_without_acceptance(self):
        transcript = synthetic_transcript(); records = transcript["records"]
        ends = [row["sequence"] for row in records if row.get("kind") == "interval-complete"]
        for case in ("complete", "unready", "nineteen", "early-end", "process-exit", "copy-failed", "interrupted"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                run = Path(root); clock = [0]; calls = []
                state_path = run / "run-status.json"
                state_path.write_text(json.dumps({"returns":0, "phase":"returning", "failure":None}))
                (run / "main-recorder-start.json").write_text(json.dumps({"complete":True,"pid":55,"limit_seconds":25,"monotonic_start":0}))
                (run / "main-recorder-readiness.json").write_text(json.dumps({"ready":True,"calibrated":case != "unready","physical_ready":True}))
                def atomic(path, data): Path(path).write_text(json.dumps(data))
                def process(index):
                    return {"calibrated":True,"pid":42,"running":not (case == "process-exit" and index == 3)}
                def snapshot(index):
                    calls.append(index)
                    if case == "interrupted" and index == 3: raise KeyboardInterrupt()
                    if case == "copy-failed" and index == 3: return {"complete":False,"index":index}
                    take = min(index, 20 if case == "nineteen" else 21)
                    end = ends[take - 1]
                    if case == "complete" and index >= 21: end = len(records)
                    path = run / "snapshots" / f"{index:06d}"; path.mkdir(parents=True)
                    rows = copy.deepcopy(records[:end])
                    if case == "early-end" and index == 20:
                        rows.append({**records[-1], "sequence":end + 1, "completed_returns":19})
                    (path / "history.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))
                    state_path.write_text(json.dumps({"returns":take - 1,"phase":"returning","failure":None}))
                    return {"complete":True,"index":index,"last_sequence":len(rows)}
                def sleep(seconds): clock[0] += seconds
                arguments = (run,"synthetic-run",42,25,snapshot,process,lambda _records:"filling",capture,atomic)
                if case == "complete":
                    result = coordinator.drive_primary_snapshots(*arguments, monotonic=lambda:clock[0], sleep=sleep)
                    self.assertTrue(result["complete"])
                    self.assertFalse(result["physical_accepted"])
                    self.assertEqual(json.loads(state_path.read_text())["phase"], "collecting")
                else:
                    expected_error = KeyboardInterrupt if case == "interrupted" else ValueError
                    with self.assertRaises(expected_error):
                        coordinator.drive_primary_snapshots(*arguments, monotonic=lambda:clock[0], sleep=sleep)
                    state = json.loads(state_path.read_text())
                    self.assertEqual(state["phase"], "incomplete")
                    self.assertTrue(state["failure"])
                self.assertEqual(calls, list(range(1, len(calls) + 1)))
                if case == "unready": self.assertEqual(calls, [])


class FixtureAdvancementTests(unittest.TestCase):
    def test_wait_init_ready_fill_exactly_once_and_refuse_bad_geometry(self):
        for bad in (False, True):
            with self.subTest(bad=bad), tempfile.TemporaryDirectory() as root:
                manifest, spawned, attachments, fixtures, core_before, core_first, elapsed = evidence()
                run = Path(root) / "run-1"; run.mkdir()
                spawned["sequence"] = 2
                first = {"phase":"preflight", "complete":True, "hello_verified":False, "identity":core_first,
                         "monotonic_start_ms":0, "monotonic_end_ms":1}
                before = {"phase":"before-attach", "complete":True, "hello_verified":False, "identity":core_before,
                          "monotonic_start_ms":1000, "monotonic_end_ms":1001}
                (run / "core-status-preflight-receipt.json").write_text(json.dumps(first))
                (run / "core-status-before-attach-receipt.json").write_text(json.dumps(before))
                expected = {key:core_first[key] for key in ("core_id", "pid", "holder_instance")}
                ready = {key:True for key in ("ready", "calibrated", "physical_ready", "recorder_live")}
                coordinator.prepare_connect_prompt(run, "run-1", expected, ready, 1100, capture.atomic_json)
                events = [spawned, replay(), *attachments]
                waiting = [{"run_id":"run-1", "phase":"waiting", "error":None, "emitted":0,
                            "control_dir":f"/owned/fixture-run-1-{index}.control"} for index in range(4)]
                calls = []
                def runner(argv, **_kwargs): calls.append(argv); return subprocess.CompletedProcess(argv, 0, "", "")
                args = (run, manifest, events, waiting, core_before, core_first, elapsed, bundle, capture, runner)
                self.assertEqual(coordinator.advance_fixture_fill(*args), "initializing")
                self.assertEqual(len(calls), 4)
                self.assertEqual(coordinator.advance_fixture_fill(*args), "waiting-ready")
                self.assertEqual(len(calls), 4)
                if bad: fixtures[0]["columns"] = 199
                ready_args = (run, manifest, events, fixtures, core_before, core_first, elapsed, bundle, capture, runner)
                if bad:
                    with self.assertRaises(bundle.EvidenceError): coordinator.advance_fixture_fill(*ready_args)
                    self.assertEqual(len(calls), 4)
                else:
                    self.assertEqual(coordinator.advance_fixture_fill(*ready_args), "filling")
                    self.assertEqual(len(calls), 8)
                    self.assertEqual(coordinator.advance_fixture_fill(*ready_args), "filling")
                    self.assertEqual(len(calls), 8)

    def test_missing_attachment_never_sends_a_control(self):
        manifest, spawned, attachments, fixtures, core_before, core_first, elapsed = evidence()
        calls = []
        def runner(argv, **_kwargs): calls.append(argv); return subprocess.CompletedProcess(argv, 0, "", "")
        with tempfile.TemporaryDirectory() as root:
            result = coordinator.advance_fixture_fill(root, manifest, [spawned, replay(), *attachments[:-1]], fixtures,
                                                      core_before, core_first, elapsed, bundle, capture, runner)
        self.assertEqual(result, "waiting-attachments")
        self.assertEqual(calls, [])


class HostFixtureReceiptTests(unittest.TestCase):
    def test_reads_real_owner_only_receipts_and_rejects_symlink(self):
        with tempfile.TemporaryDirectory() as outer:
            root = Path(outer) / "run-1"; root.mkdir(mode=0o700)
            allocation = {"host_run_dir":str(root), "host_exec_prefix":[]}
            manifest = {"run_id":"run-1", "panes":2, "fixture_script":str(root / "history-fixture.py")}
            receipt = root / "fixture-run-1-0.json"
            receipt.write_text(json.dumps({"run_id":"run-1", "phase":"waiting"})); receipt.chmod(0o600)
            rows = coordinator.read_host_fixtures(allocation, manifest, Path(outer)/"first.json", capture, subprocess.run)
            self.assertEqual(len(rows), 1)
            receipt2 = root / "fixture-run-1-1.json"
            receipt2.symlink_to(receipt)
            with self.assertRaises(capture.CaptureError):
                coordinator.read_host_fixtures(allocation, manifest, Path(outer)/"second.json", capture, subprocess.run)
            receipt2.unlink()
            receipt2.write_text(json.dumps({"run_id":"different"})); receipt2.chmod(0o600)
            with self.assertRaises(capture.CaptureError):
                coordinator.read_host_fixtures(allocation, manifest, Path(outer)/"third.json", capture, subprocess.run)


class PreconnectCoreEvidenceTests(unittest.TestCase):
    def test_immutable_preconnect_sample_is_joined_only_to_actual_app_hello(self):
        transcript = synthetic_transcript(); spawned = transcript["records"][1]
        with tempfile.TemporaryDirectory() as parent:
            run = Path(parent) / "synthetic-run"; run.mkdir()
            (run / "core-status-preflight-receipt.json").write_text(json.dumps(transcript["core_samples"][0]))
            before = run / "core-status-before-attach-receipt.json"; before.write_text(transcript["core_before_raw"])
            original = before.read_bytes()
            ready = {key:True for key in ("ready", "calibrated", "physical_ready", "recorder_live")}
            prompt = coordinator.prepare_connect_prompt(run, run.name, transcript["expected_host_core"], ready, 1100, capture.atomic_json)
            with self.assertRaisesRegex(ValueError, "app hello"):
                coordinator.join_app_hello(run, {**spawned,"core_id":"different"}, transcript["expected_host_core"], 1500, capture.atomic_json)
            join = coordinator.join_app_hello(run, spawned, transcript["expected_host_core"], 1500, capture.atomic_json)
            self.assertTrue(join["verified"])
            self.assertEqual(join["before_sha256"], prompt["before_sha256"])
            self.assertEqual(before.read_bytes(), original)
            self.assertFalse(json.loads(before.read_text())["hello_verified"])
            before.write_bytes(original + b" ")
            with self.assertRaisesRegex(ValueError, "rewritten"):
                coordinator.validate_connect_prompt(run, transcript["expected_host_core"])

    def test_producer_refuses_missing_join_post_prompt_sample_and_false_hello(self):
        for case in ("missing", "post-prompt", "rewritten", "premature-hello"):
            with self.subTest(case=case):
                transcript = synthetic_transcript()
                if case == "missing": transcript.pop("core_hello_join")
                elif case == "rewritten": transcript["core_before_raw"] += " "
                else:
                    before = transcript["core_samples"][1]
                    if case == "post-prompt": before["monotonic_end_ms"] = 1200
                    else: before["hello_verified"] = True
                    raw = json.dumps(before, sort_keys=True) + "\n"
                    digest = hashlib.sha256(raw.encode()).hexdigest()
                    transcript["core_before_raw"] = raw
                    transcript["connect_prompt"]["before_sha256"] = digest
                    transcript["core_hello_join"]["before_sha256"] = digest
                with self.assertRaises(bundle.EvidenceError): bundle.synthetic_candidate(transcript)


class ProcessMonitorAdapterTests(unittest.TestCase):
    def test_real_command_shape_is_retained_but_unmapped_process_is_not_live(self):
        for case in ("success", "failed", "json-error"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                def runner(argv, **_kwargs):
                    self.assertEqual(argv[:5], ["xcrun", "devicectl", "device", "info", "processes"])
                    output = Path(argv[argv.index("--json-output") + 1])
                    output.write_text(json.dumps({"info":{"outcome":"success"}, "error":"bad" if case == "json-error" else None}))
                    return subprocess.CompletedProcess(argv, 1 if case == "failed" else 0, "stdout", "stderr")
                if case == "success":
                    result = capture.collect_process_sample(root, "device-id", 42, 1, runner)
                    self.assertTrue(result["capture_complete"])
                    self.assertFalse(result["calibrated"])
                    self.assertIsNone(result["running"])
                else:
                    with self.assertRaises(capture.CaptureError):
                        capture.collect_process_sample(root, "device-id", 42, 1, runner)
                state = json.loads((Path(root) / "processes-monitor-000001-status.json").read_text())
                self.assertEqual(state["capture_complete"], case == "success")
                self.assertFalse(state["calibrated"])
                self.assertIsNone(state["running"])
                with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                    capture.collect_process_sample(root, "device-id", 42, 1, runner)

    def test_host_retains_matching_device_process_sample_without_calibrating_it(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as root:
            allocation = {"run_id":"run-1", "device_run_dir":"/checkout/target/history-runs/run-1",
                          "device_exec_prefix":["device"], "device_machine":"mini"}
            result = {"index":1,"device":"device-id","pid":42,"capture_complete":True,"calibrated":False,"running":None}
            adapter = mock.Mock(); adapter.run_literal.return_value = json.dumps(result)
            def pull(_run, _source, destination, *_args):
                destination.write_text(json.dumps(result if destination.name == "status.json" else {"info":{"outcome":"success"}}))
            adapter.pull_text.side_effect = pull
            retained = coordinator.collect_owned_process_sample(root, allocation, "device-id", 42, 1, adapter)
            self.assertEqual(retained, result)
            self.assertEqual(adapter.pull_text.call_count, 2)
            with self.assertRaises(FileExistsError):
                coordinator.collect_owned_process_sample(root, allocation, "device-id", 42, 1, adapter)
            second = {**result, "index":2}
            adapter.run_literal.return_value = json.dumps(second)
            def altered(_run, _source, destination, *_args):
                destination.write_text(json.dumps({**second, "pid":99} if destination.name == "status.json" else {}))
            adapter.pull_text.side_effect = altered
            with self.assertRaisesRegex(ValueError, "does not match"):
                coordinator.collect_owned_process_sample(root, allocation, "device-id", 42, 2, adapter)


class CrashInventoryAdapterTests(unittest.TestCase):
    def test_fresh_system_crash_inventory_never_defaults_to_no_crashes(self):
        for case in ("success", "failed", "json-error"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root:
                def runner(argv, **_kwargs):
                    self.assertEqual(argv[:5], ["xcrun", "devicectl", "device", "info", "files"])
                    self.assertEqual(argv[argv.index("--domain-type") + 1], "systemCrashLogs")
                    output = Path(argv[argv.index("--json-output") + 1])
                    output.write_text(json.dumps({"info":{"outcome":"success"},"error":"bad" if case == "json-error" else None}))
                    return subprocess.CompletedProcess(argv, 1 if case == "failed" else 0, "stdout", "stderr")
                if case == "success":
                    result = capture.collect_crash_inventory(root, "device-id", "after", runner)
                    self.assertTrue(result["capture_complete"])
                else:
                    with self.assertRaises(capture.CaptureError): capture.collect_crash_inventory(root, "device-id", "after", runner)
                status = json.loads((Path(root) / "crash-inventory-after-status.json").read_text())
                self.assertFalse(status["calibrated"])
                self.assertFalse(status["reports_complete"])
                self.assertEqual(status["capture_complete"], case == "success")
                with self.assertRaisesRegex(capture.CaptureError, "reuse"):
                    capture.collect_crash_inventory(root, "device-id", "after", runner)

    def test_host_requires_completed_run_and_two_ordered_uncalibrated_inventories(self):
        from unittest import mock
        transcript = synthetic_transcript(); records = transcript["records"]
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); (run / "device-evidence").mkdir()
            (run / "device-evidence/launch-status.json").write_text(json.dumps({"complete":True,"pid":42}))
            history = run / "history.jsonl"
            history.write_text("".join(json.dumps(row) + "\n" for row in records))
            allocation = {"run_id":"synthetic-run", "device_run_dir":"/checkout/target/history-runs/synthetic-run",
                          "device_exec_prefix":["device"], "device_machine":"mini"}
            adapter = mock.Mock(); adapter.parse_completed_receipts.side_effect = capture.parse_completed_receipts
            current = {"phase":"after","device":"device-id","capture_complete":True,"calibrated":False,
                       "reports_complete":False,"monotonic_start_ns":10,"monotonic_end_ns":20}
            def execute(*_args, **_kwargs): return json.dumps(current)
            def pull(_run, _source, destination, *_args):
                destination.write_text(json.dumps(current if destination.name == "status.json" else {"info":{"outcome":"success"}}))
            adapter.run_literal.side_effect = execute; adapter.pull_text.side_effect = pull
            retained = coordinator.collect_owned_crash_inventory(run, allocation, "device-id", 42, "after", history, adapter)
            self.assertFalse(retained["reports_complete"])
            current.update(phase="final", monotonic_start_ns=21, monotonic_end_ns=22)
            retained = coordinator.collect_owned_crash_inventory(run, allocation, "device-id", 42, "final", history, adapter)
            self.assertFalse(retained["calibrated"])
            self.assertEqual(adapter.run_literal.call_count, 2)
            with self.assertRaises(FileExistsError):
                coordinator.collect_owned_crash_inventory(run, allocation, "device-id", 42, "final", history, adapter)

    def test_incomplete_history_cannot_start_crash_inventory(self):
        from unittest import mock
        rows = synthetic_transcript()["records"][:-1]
        with tempfile.TemporaryDirectory() as root:
            run = Path(root); (run / "device-evidence").mkdir()
            (run / "device-evidence/launch-status.json").write_text(json.dumps({"complete":True,"pid":42}))
            history = run / "history.jsonl"; history.write_text("".join(json.dumps(row) + "\n" for row in rows))
            allocation = {"run_id":"synthetic-run", "device_run_dir":"/checkout/target/history-runs/synthetic-run",
                          "device_exec_prefix":["device"], "device_machine":"mini"}
            result = {"phase":"after","device":"device-id","capture_complete":True,"calibrated":False,
                      "reports_complete":False,"monotonic_start_ns":10,"monotonic_end_ns":20}
            adapter = mock.Mock(); adapter.parse_completed_receipts.side_effect = capture.parse_completed_receipts
            adapter.run_literal.return_value = json.dumps(result)
            def pull(_run, _source, destination, *_args):
                destination.write_text(json.dumps(result if destination.name == "status.json" else {}))
            adapter.pull_text.side_effect = pull
            with self.assertRaises(capture.CaptureError):
                coordinator.collect_owned_crash_inventory(run, allocation, "device-id", 42, "after", history, adapter)
            adapter.run_literal.assert_not_called()
