"""Evidence joins for the history gate; missing evidence is never a pass."""

from pathlib import PurePosixPath
import re


class EvidenceError(Exception):
    """Raw observations do not establish the required experiment."""


def attachment_join(manifest, spawned, ready_events, core_before, core_first, elapsed_ms):
    """Join the allocated core and four blank, distinct app attachments."""
    if not isinstance(manifest, dict) or not isinstance(spawned, dict):
        raise EvidenceError("missing run manifest or spawn receipt")
    run_id = manifest.get("run_id")
    if not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id):
        raise EvidenceError("invalid run identity")
    panes, columns = manifest.get("panes"), manifest.get("columns")
    if type(panes) is not int or panes != 4 or type(columns) is not int or columns != 200:
        raise EvidenceError("primary gate needs four panes at 200 columns")
    if not isinstance(core_first, dict) or not isinstance(core_before, dict):
        raise EvidenceError("missing core boot samples")
    for key in ("core_id", "pid", "holder_instance", "uptime_ms"):
        if key not in core_first or key not in core_before:
            raise EvidenceError("incomplete core boot identity")
    if (not isinstance(core_first["core_id"], str) or not core_first["core_id"]
            or type(core_first["pid"]) is not int or core_first["pid"] <= 0
            or not isinstance(core_first["holder_instance"], str) or not core_first["holder_instance"]):
        raise EvidenceError("invalid core boot identity")
    if (core_first["core_id"] != core_before["core_id"] or core_first["pid"] != core_before["pid"]
            or core_first["holder_instance"] != core_before["holder_instance"]
            or type(elapsed_ms) is not int or elapsed_ms < 0
            or type(core_first["uptime_ms"]) is not int or type(core_before["uptime_ms"]) is not int
            or core_before["uptime_ms"] < max(core_first["uptime_ms"], elapsed_ms)):
        raise EvidenceError("core boot changed before fill")
    ids, tabs, connection = spawned.get("terminal_ids"), spawned.get("tab_ids"), spawned.get("connection_id")
    if (spawned.get("kind") != "fixture-spawned" or spawned.get("run_id") != run_id
            or spawned.get("host") != manifest.get("host") or spawned.get("core_id") != core_before["core_id"]
            or type(connection) is not int or not isinstance(ids, list) or len(ids) != panes + 1
            or any(not isinstance(item, str) or not item for item in ids) or len(set(ids)) != len(ids)
            or not isinstance(tabs, list) or len(tabs) != 2 or any(not isinstance(tab, str) or not tab for tab in tabs)
            or tabs[0] == tabs[1]):
        raise EvidenceError("fixture spawn identity does not match allocation")
    if not isinstance(ready_events, list) or len(ready_events) != panes:
        raise EvidenceError("missing four blank attachment receipts")
    attachments, seen, events = set(), set(), {}
    for event in ready_events:
        if not isinstance(event, dict):
            raise EvidenceError("invalid attachment receipt")
        terminal, attachment = event.get("terminal_id"), event.get("attachment_id")
        if (event.get("kind") != "attachment-ready" or event.get("run_id") != run_id
                or event.get("host") != manifest.get("host") or event.get("tab_id") != tabs[0]
                or type(event.get("connection_id")) is not int or event["connection_id"] != connection
                or type(event.get("epoch")) is not int or event["epoch"] != 0
                or terminal not in ids[:panes] or terminal in seen
                or not isinstance(attachment, str) or not attachment or attachment in attachments
                or event.get("columns") != columns or event.get("request_columns") != columns
                or type(event.get("live_rows")) is not int or event["live_rows"] <= 0
                or event.get("blank") is not True or type(event.get("history_rows")) is not int
                or event["history_rows"] != 0 or type(event.get("offset")) is not int or event["offset"] != 0):
            raise EvidenceError("attachment identity, geometry, or blank state mismatch")
        seen.add(terminal)
        attachments.add(attachment)
        events[terminal] = event
    script = manifest.get("fixture_script")
    if not isinstance(script, str) or not PurePosixPath(script).is_absolute() or ".." in PurePosixPath(script).parts:
        raise EvidenceError("invalid owned fixture script")
    directory = PurePosixPath(script).parent
    return run_id, panes, columns, ids, events, script, directory


def fill_controls(manifest, spawned, ready_events, fixtures, core_before, core_first, elapsed_ms, replay=None):
    """Plan fills only after the same four attached and blank panes match PTYs."""
    run_id, panes, columns, ids, events, script, directory = attachment_join(
        manifest, spawned, ready_events, core_before, core_first, elapsed_ms
    )
    if (not isinstance(replay, dict) or replay.get("kind") != "initial-replay"
            or replay.get("run_id") != run_id or replay.get("connection_id") != spawned.get("connection_id")
            or type(replay.get("epoch")) is not int
            or any(event.get("epoch") != replay["epoch"] for event in events.values())):
        raise EvidenceError("missing or mismatched initial replay receipt")
    replay_panes = replay.get("panes")
    if not isinstance(replay_panes, list) or len(replay_panes) != panes:
        raise EvidenceError("initial replay does not cover four panes")
    replay_ids, requests = set(), set()
    for item in replay_panes:
        if (not isinstance(item, dict) or item.get("terminal_id") not in ids[:panes]
                or type(item.get("request_id")) is not int or item["request_id"] <= 0
                or type(item.get("payload_bytes")) is not int or item["payload_bytes"] < 0):
            raise EvidenceError("invalid initial replay measurement")
        replay_ids.add(item["terminal_id"])
        requests.add(item["request_id"])
    if len(replay_ids) != panes or len(requests) != panes:
        raise EvidenceError("duplicate initial replay attachment")
    if not isinstance(fixtures, list) or len(fixtures) != panes:
        raise EvidenceError("missing four PTY readiness receipts")
    controls = []
    for index, terminal in enumerate(ids[:panes]):
        matches = [row for row in fixtures if isinstance(row, dict) and row.get("terminal") == terminal]
        if len(matches) != 1:
            raise EvidenceError("missing or duplicate PTY identity")
        item, event = matches[0], events[terminal]
        expected_dir = str(directory / f"fixture-{run_id}-{index}.control")
        if (item.get("run_id") != run_id or item.get("phase") != "ready"
                or "error" not in item or item["error"] is not None or type(item.get("emitted")) is not int or item["emitted"] != 0
                or item.get("columns") != columns or type(item.get("live_rows")) is not int
                or item["live_rows"] != event["live_rows"]
                or item.get("control_dir") != expected_dir):
            raise EvidenceError("PTY readiness, run identity, or geometry mismatch")
        controls.append(["python3", "-I", "-B", script, "control", "--control-dir", expected_dir,
                         "--run-id", run_id, "--sequence", "2", "--op", "fill"])
    return controls


def init_controls(manifest, spawned, ready_events, waiting, core_before, core_first, elapsed_ms):
    """Bind returned terminal IDs to four already-attached silent host fixtures."""
    run_id, panes, _columns, ids, _events, script, directory = attachment_join(
        manifest, spawned, ready_events, core_before, core_first, elapsed_ms
    )
    if not isinstance(waiting, list) or len(waiting) != panes:
        raise EvidenceError("missing four waiting PTY receipts")
    controls = []
    for index, terminal in enumerate(ids[:panes]):
        expected_dir = str(directory / f"fixture-{run_id}-{index}.control")
        matches = [row for row in waiting if isinstance(row, dict) and row.get("control_dir") == expected_dir]
        if len(matches) != 1:
            raise EvidenceError("missing or duplicate waiting PTY control")
        item = matches[0]
        if (item.get("run_id") != run_id or item.get("phase") != "waiting"
                or "error" not in item or item["error"] is not None
                or type(item.get("emitted")) is not int or item["emitted"] != 0):
            raise EvidenceError("waiting PTY does not belong to this run")
        controls.append(["python3", "-I", "-B", script, "control", "--control-dir", expected_dir,
                         "--run-id", run_id, "--sequence", "1", "--op", "init", "--terminal", terminal])
    return controls


def send_controls(run_dir, manifest, spawned, ready_events, fixtures, core_before, core_first,
                  elapsed_ms, capture, runner, *, phase, replay=None):
    """Validate all evidence before sending any one-shot owned control."""
    from pathlib import Path
    if phase not in ("init", "fill"):
        raise EvidenceError("invalid fixture control phase")
    status = Path(run_dir) / f"{phase}-status.json"
    if status.exists():
        raise EvidenceError("refuse to reuse fixture control status")
    receipts = []
    outcome = {"complete": False, "sent": receipts, "error": None}
    try:
        validator = init_controls if phase == "init" else fill_controls
        controls = validator(manifest, spawned, ready_events, fixtures, core_before, core_first, elapsed_ms, replay) if phase == "fill" else validator(
            manifest, spawned, ready_events, fixtures, core_before, core_first, elapsed_ms)
        prefix = manifest.get("host_exec_prefix")
        if not isinstance(prefix, list):
            raise EvidenceError("host execution prefix is missing")
        capture.atomic_json(status, outcome)
        for index, command in enumerate(controls):
            receipt = Path(run_dir) / f"fixture-{phase}-{index}.json"
            capture.run_literal(prefix, command, receipt, runner=runner)
            receipts.append(str(receipt))
            capture.atomic_json(status, outcome)
        outcome["complete"] = True
    except (EvidenceError, capture.CaptureError, OSError) as error:
        outcome["error"] = str(error)
        capture.atomic_json(status, outcome)
        raise
    capture.atomic_json(status, outcome)
    return receipts


def send_fill_controls(run_dir, manifest, spawned, ready_events, fixtures, core_before, core_first,
                       elapsed_ms, capture, runner, replay=None):
    return send_controls(run_dir, manifest, spawned, ready_events, fixtures, core_before, core_first,
                         elapsed_ms, capture, runner, phase="fill", replay=replay)
