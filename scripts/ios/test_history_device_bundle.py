"""Evidence joins use the app and host producer shapes, not device results."""

import copy
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

import history_device_bundle as bundle
import history_device_capture as capture


def evidence():
    manifest = {"run_id": "run-1", "host": "owned-host", "panes": 4, "columns": 200,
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
