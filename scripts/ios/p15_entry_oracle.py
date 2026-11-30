"""Validate installed entry evidence without promoting host proof to device proof."""

import math

ALPHA = "qa@alpha.p15-entry.invalid"
BETA = "qa@beta.p15-entry.invalid"
PATH_A = "/tmp/a  b-c.toml"
PATH_B = "/tmp/b  c-d.toml"
REQUIRED_GATES = frozenset({"installed_entry", "mac_inflight"})


def evidence_scope(host_evidence=None):
    host = "UNVERIFIED"
    if host_evidence is not None:
        if not isinstance(host_evidence, dict) or host_evidence.get("scope") != "mac-real-ssh":
            raise ValueError("host evidence has wrong scope")
        cases = host_evidence.get("cases")
        if not isinstance(cases, list) or {case.get("kind") for case in cases} != {"trust", "credential"}:
            raise ValueError("host evidence lacks trust and credential cases")
        for case in cases:
            records = case.get("receiver_records")
            if not isinstance(records, list):
                raise ValueError("missing raw receiver records")
            execs = [row for row in records if row.get("event") == "exec"]
            runs = [row for row in records if row.get("event") == "run"]
            ends = [row for row in records if row.get("event") in ("end", "signal")]
            if len(execs) != 2 or not runs or len(ends) < 2:
                raise ValueError("receiver event counts are incomplete")
            first, second = execs[0].get("t"), execs[1].get("t")
            run = runs[0].get("t")
            settled, observed = case.get("local_settled"), case.get("observed_until")
            if not all(isinstance(value, (int, float)) and math.isfinite(value) for value in (first, second, run, settled, observed)):
                raise ValueError("receiver timestamps missing")
            if not first < second or run - first < 17 or not second <= settled < second + 18 or observed < second + 20:
                raise ValueError("receiver delay, local settlement or no-next-exec window invalid")
            if not any(row.get("t", 0) >= second for row in ends):
                raise ValueError("receiver end after invalidation missing")
        host = "PASS"
    return {"mac_real_ssh_inflight": host, "device_inflight": "UNVERIFIED",
            "device_key_rotation": "DEFERRED: decision-a5-defer.json; next real rotation includes SSM public-key update and all-host convergence",
            "required_gates": sorted(REQUIRED_GATES)}


def delivered_text(messages):
    result = []
    for message in messages:
        if "ClientShellPaneInput" not in message:
            continue
        payload = message["ClientShellPaneInput"]
        if payload.get("pane_id") != "w1:p1":
            raise ValueError("wrong receiving pane")
        for event in payload["events"]:
            if set(event) != {"TextCommit"}:
                raise ValueError("unexpected terminal input kind")
            result.append(event["TextCommit"])
    return "".join(result)


def validate(sidecar, messages, events, *, terminated, host_evidence=None):
    if terminated is not True:
        raise ValueError("collection occurred before app termination")
    if not isinstance(sidecar, dict) or sidecar.get("version") != 1:
        raise ValueError("wrong sidecar version")
    expected = {ALPHA: {"path": PATH_A, "reader": None}, BETA: {"path": PATH_B, "reader": None}}
    if sidecar.get("files") != expected:
        raise ValueError("saved target, path, profile or revocation mismatch")
    if delivered_text(messages) != "P15ENTRY-startP15ENTRY-end":
        raise ValueError("terminal FIFO differs or entry text leaked")
    names = [event.get("name") for event in events]
    wanted = ["P15ENTRY-start", f"open-{ALPHA}", "default-off", "typed", "save-off",
              "approval-on", "save-read", "read-again", "late-callback", "P15ENTRY-end", "switch", f"open-{BETA}",
              "typed", "save-off", "switch", f"open-{ALPHA}", "reopen-approved",
              "invalid-draft", f"open-{ALPHA}", "invalid-discarded", f"open-{ALPHA}", "background-return", f"open-{ALPHA}",
              "failed-off", f"open-{ALPHA}", "failed-off-reopen", f"open-{ALPHA}",
              "failed-off-relaunch", "off-saved", "early-edit"]
    if names != wanted:
        raise ValueError("installed UI event sequence missing or duplicated")
    def entry(name):
        matches = [event for event in events if event.get("name") == name]
        if len(matches) != 1:
            raise ValueError("ambiguous UI event " + name)
        state = matches[0].get("state")
        if not isinstance(state, dict) or not isinstance(state.get("host_settings_entry"), dict):
            raise ValueError("missing entry state " + name)
        return state["host_settings_entry"]
    late = next(event for event in events if event["name"] == "late-callback")["state"].get("host_entry_late_callback", {})
    if late.get("result") != "refused" or late.get("scope") != "installed-app callback gate (Simulator), not a physical UIKit IME":
        raise ValueError("retired callback was not refused in the installed simulator")
    if entry("default-off").get("desired_approval") is not False:
        raise ValueError("initial consent not off")
    on = entry("approval-on")
    saved = entry("save-read")
    again = entry("read-again")
    if saved.get("saved_approval") is not True or saved.get("read_intents") != on.get("read_intents", -2) + 1:
        raise ValueError("save and read did not carry one explicit intent")
    if again.get("read_intents") != saved.get("read_intents", -2) + 1:
        raise ValueError("read again did not carry one explicit intent")
    for name in ("save-read", "read-again"):
        e = entry(name)
        if "Unavailable" not in e.get("availability", "") or e.get("read_request") is not None:
            raise ValueError("mock fixture was misreported as an SSH read")
    if entry("invalid-draft").get("valid") is not False or entry("invalid-discarded").get("draft_path") != PATH_A:
        raise ValueError("invalid draft was accepted or replaced saved bytes")
    if entry("background-return").get("read_intents") != again.get("read_intents"):
        raise ValueError("background return caused an automatic read")
    if entry("failed-off").get("denied") is not True or entry("failed-off-reopen").get("denied") is not True:
        raise ValueError("failed revocation did not remain denied")
    relaunched = entry("failed-off-relaunch")
    if relaunched.get("desired_approval") is not True or relaunched.get("read_intents") != 0:
        raise ValueError("relaunch did not show persisted consent without a read")
    if entry("off-saved").get("saved_approval") is not False:
        raise ValueError("final OFF was not durably read back")
    early = entry("early-edit")
    if early.get("draft_path") != "/tmp/early-draft" or early.get("io") != "unsaved":
        raise ValueError("early edit was overwritten or claimed saved")
    return {"installed_entry": "PASS", "evidence_scope": evidence_scope(host_evidence)}
