import copy
import unittest

import p15_entry_oracle as oracle


def sample():
    sidecar = {"version": 1, "files": {
        oracle.ALPHA: {"path": oracle.PATH_A, "reader": None},
        oracle.BETA: {"path": oracle.PATH_B, "reader": None},
    }}
    messages = [{"ClientShellPaneInput": {"pane_id": "w1:p1", "events": [
        {"TextCommit": "P15ENTRY-start"}, {"TextCommit": "P15ENTRY-end"}]}}]
    names = ["P15ENTRY-start", f"open-{oracle.ALPHA}", "default-off", "typed", "save-off",
             "approval-on", "save-read", "read-again", "late-callback", "P15ENTRY-end", "switch", f"open-{oracle.BETA}",
             "typed", "save-off", "switch", f"open-{oracle.ALPHA}", "reopen-approved",
             "invalid-draft", f"open-{oracle.ALPHA}", "invalid-discarded", f"open-{oracle.ALPHA}", "background-return", f"open-{oracle.ALPHA}",
             "failed-off", f"open-{oracle.ALPHA}", "failed-off-reopen", f"open-{oracle.ALPHA}",
             "failed-off-relaunch", "off-saved", "early-edit"]
    events = [{"name": name, "state": {"host_settings_entry": {}}} for name in names]
    data = {
        "default-off": {"desired_approval": False},
        "approval-on": {"read_intents": 0},
        "save-read": {"saved_approval": True, "read_intents": 1, "availability": "Unavailable", "read_request": None},
        "read-again": {"read_intents": 2, "availability": "Unavailable", "read_request": None},
        "invalid-draft": {"valid": False}, "invalid-discarded": {"draft_path": oracle.PATH_A},
        "background-return": {"read_intents": 2},
        "failed-off": {"denied": True}, "failed-off-reopen": {"denied": True},
        "failed-off-relaunch": {"desired_approval": True, "read_intents": 0},
        "off-saved": {"saved_approval": False},
        "early-edit": {"draft_path": "/tmp/early-draft", "io": "unsaved"},
    }
    for event in events:
        event["state"]["host_settings_entry"].update(data.get(event["name"], {}))
    next(event for event in events if event["name"] == "late-callback")["state"]["host_entry_late_callback"] = {"result": "refused", "scope": "installed-app callback gate (Simulator), not a physical UIKit IME"}
    return sidecar, messages, events


def host_sample():
    # Sanitized from the 2026-11-30 private Mac SSH receiver's JSONL and
    # its local settlement/observation output; only event names and times remain.
    values = {
        'trust': (1796062773.066, 1796062793.046, [
            ('exec', 1796062754.820704), ('run', 1796062772.831837), ('end', 1796062772.884182),
            ('exec', 1796062773.028309), ('run', 1796062791.032508), ('end', 1796062791.122541)]),
        'credential': (1796062811.759, 1796062831.737, [
            ('exec', 1796062793.4881861), ('run', 1796062811.499138), ('end', 1796062811.572841),
            ('exec', 1796062811.713143), ('run', 1796062829.7219179), ('end', 1796062829.784535)]),
    }
    return {'scope': 'mac-real-ssh', 'cases': [
        {'kind': kind, 'local_settled': settled, 'observed_until': observed,
         'receiver_records': [{'event': event, 't': timestamp} for event, timestamp in records]}
        for kind, (settled, observed, records) in values.items()]}



class EntryOracleTests(unittest.TestCase):
    def test_real_shaped_report_accepts_explicit_device_deferral(self):
        sidecar, messages, events = sample()
        report = oracle.validate(sidecar, messages, events, terminated=True, host_evidence=host_sample())
        self.assertEqual(report["installed_entry"], "PASS")
        self.assertEqual(report["evidence_scope"]["mac_real_ssh_inflight"], "PASS")
        self.assertEqual(report["evidence_scope"]["device_inflight"], "UNVERIFIED")

    def test_sh1_371_report_does_not_require_device_key_rotation(self):
        report = oracle.evidence_scope(host_sample())
        self.assertNotIn("device_key_rotation", report["required_gates"])
        for word in ("DEFERRED", "decision-a5-defer.json", "SSM", "convergence"):
            self.assertIn(word, report["device_key_rotation"])

    def test_mac_inflight_proof_never_marks_device_inflight_pass(self):
        self.assertEqual(oracle.evidence_scope(host_sample())["device_inflight"], "UNVERIFIED")
        self.assertEqual(oracle.evidence_scope()["mac_real_ssh_inflight"], "UNVERIFIED")

    def test_actual_sidecar_fifo_ui_and_termination_negatives(self):
        sidecar, messages, events = sample()
        for mutation in ("wrong-target", "wrong-profile", "wrong-root", "missing-save", "duplicate-action",
                         "leaked-input", "truncated-record", "auto-read", "stale-accepted", "not-terminated"):
            disk, wire, ui = copy.deepcopy((sidecar, messages, events))
            terminated = True
            if mutation == "wrong-target": disk["files"]["other"] = disk["files"].pop(oracle.BETA)
            if mutation == "wrong-profile": disk["files"][oracle.ALPHA]["reader"] = "python3-isolated-1"
            if mutation == "wrong-root": disk = {"version": 1, "files": {}}
            if mutation == "missing-save": ui = [event for event in ui if event["name"] != "save-read"]
            if mutation == "duplicate-action": ui.append(copy.deepcopy(ui[-1]))
            if mutation == "leaked-input": wire[0]["ClientShellPaneInput"]["events"].append({"TextCommit": oracle.PATH_A})
            if mutation == "truncated-record": wire[0]["ClientShellPaneInput"].pop("events")
            if mutation == "auto-read": next(e for e in ui if e["name"] == "failed-off-relaunch")["state"]["host_settings_entry"]["read_intents"] = 1
            if mutation == "stale-accepted": next(e for e in ui if e["name"] == "late-callback")["state"]["host_entry_late_callback"]["result"] = "accepted"
            if mutation == "not-terminated": terminated = False
            with self.subTest(mutation=mutation), self.assertRaises((ValueError, KeyError)):
                oracle.validate(disk, wire, ui, terminated=terminated)

    def test_incomplete_or_wrong_scope_host_receipt_cannot_pass(self):
        host = host_sample()
        host["cases"][0]["receiver_records"] = host["cases"][0]["receiver_records"][:-1]
        with self.assertRaises(ValueError): oracle.evidence_scope(host)
        with self.assertRaises(ValueError): oracle.evidence_scope({"scope": "simulator", "cases": []})


if __name__ == "__main__":
    unittest.main()
