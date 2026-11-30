"""Status and device QA evidence presentation."""

import json
from datetime import datetime, timezone


OWNER_ACTIONS = [
    "Connect to the allocated disposable target once after the helper signals readiness.",
    "Perform 20 parking-to-target returns: 20 away and 20 back selections, waiting after each return.",
    "After the primary gate, follow the helper prompts for the other five cases: one, two and four panes at 120 columns, and one and two at 200.",
    "Perform one separate disconnect/reconnect cycle and one physical scroll plus Jump to bottom; confirm the feel.",
    "For the live-editor check, perform one extra away/back pair: two tab selections.",
    "Perform one Japanese composition and commit and one hardware-keyboard input; confirm the feel and candidate/cursor alignment.",
]
CONTROLLER_ALLOCATION_INPUTS = [
    "disposable host and core session", "effective 50.0 MB history configuration",
    "device and hardware identifiers", "device_machine and device execution prefix",
    "host execution prefix, owner-only runtime/state directories, socket, protected sessions and observed core identity",
    "recorder time limit (1–7200 seconds), post-gate reserve (600–7200 seconds) and device run/read/status/remove prefixes",
    "mini build and M5 device slot", "memory metric if physical footprint is unavailable",
]


CALIBRATION_SAMPLES = {
    "Activity Monitor memory export": "calibration-memory.xml",
    "device process listing": "processes-before.json",
    "systemCrashLogs inventory": "crashes-before.json",
    "device crash report": "calibration-report.ips",
}


def calibration_status(run):
    """Only name retained samples here; no file alone calibrates a parser."""
    result = []
    for label, name in CALIBRATION_SAMPLES.items():
        path = run / name
        state = "file present, parser uncalibrated" if path.is_file() and path.stat().st_size > 0 else "missing"
        result.append({"sample": label, "file": name, "state": state})
    return result


def status(run):
    path = run / "run-status.json"
    if not path.is_file():
        raise ValueError("run status is missing")
    with path.open(encoding="utf-8") as stream:
        data = json.load(stream)
    for key in ("phase", "updated_at", "pane_counts", "returns", "owner_action", "failure"):
        if key not in data:
            raise ValueError(f"run status lacks {key}")
    try:
        updated = datetime.fromisoformat(data["updated_at"])
        if updated.tzinfo is None:
            raise ValueError("status timestamp has no timezone")
        age = (datetime.now(timezone.utc) - updated).total_seconds()
        if age < -5:
            raise ValueError("status timestamp is in the future")
    except (TypeError, ValueError) as error:
        raise ValueError(f"invalid status timestamp: {error}") from error
    active = data["phase"] in {"selecting-device", "building", "installing", "calibrating",
                               "filling", "returning", "collecting"}
    data["stale"] = bool(active and age > 120)
    if data["stale"]:
        data["stale_detail"] = "latest active-run receipt is stale; inspect the retained evidence"
    data["calibration_samples"] = calibration_status(run)
    data["required_owner_actions"] = OWNER_ACTIONS
    data["controller_allocation_inputs"] = CONTROLLER_ALLOCATION_INPUTS
    install_status = run / "install-status.json"
    if install_status.is_file():
        with install_status.open(encoding="utf-8") as stream:
            install = json.load(stream)
        if not install.get("complete"):
            data.update(phase="incomplete", failure=install.get("error") or "install failed",
                        owner_action=install.get("owner_action") or "rerun the install step")
    for cleanup_path in sorted(run.glob("fixture-cleanup-*.json")):
        if cleanup_path.name.startswith("fixture-cleanup-command-"):
            continue
        with cleanup_path.open(encoding="utf-8") as stream:
            cleanup = json.load(stream)
        if not isinstance(cleanup, dict) or cleanup.get("complete") is not True:
            failure = cleanup.get("error") if isinstance(cleanup, dict) else "invalid fixture cleanup receipt"
            if failure:
                data.update(phase="incomplete", failure=failure,
                            owner_action="wait for the controller to inspect fixture cleanup")
            elif datetime.now(timezone.utc).timestamp() - cleanup_path.stat().st_mtime > 120:
                data.update(stale=True, stale_detail="fixture cleanup receipt is stale; inspect owned terminals")
    readiness = run / "main-recorder-readiness.json"
    if readiness.is_file():
        with readiness.open(encoding="utf-8") as stream: data["trace_readiness"] = json.load(stream)
        if data["trace_readiness"].get("physical_ready") is not True:
            data.update(phase="incomplete", failure=data["trace_readiness"].get("error") or "xctrace start notification is uncalibrated",
                        owner_action="wait for the controller; do not connect the target yet")
    recorder_status = run / "main-recorder-end.json"
    recorder_start = run / "main-recorder-start.json"
    if recorder_start.is_file() and not recorder_status.exists():
        with recorder_start.open(encoding="utf-8") as stream:
            started = json.load(stream)
        data["recorder"] = {"state": "end-receipt-missing", "pid": started.get("pid"),
                            "address": started.get("address"), "error": started.get("error")}
        if started.get("error"):
            data.update(phase="incomplete", failure=started["error"],
                        owner_action="wait for the controller to inspect the recorder")
        elif datetime.now(timezone.utc).timestamp() - recorder_start.stat().st_mtime > 120:
            data.update(stale=True, stale_detail="recorder has no end receipt; inspect the owned recorder")
    if recorder_status.is_file():
        with recorder_status.open(encoding="utf-8") as stream:
            recorder = json.load(stream)
        data["recorder"] = recorder
        if recorder.get("state") in ("failed", "incomplete"):
            data.update(phase="incomplete", failure=recorder.get("error") or "recorder is incomplete",
                        owner_action="wait for the controller to inspect the recorder")
        elif recorder.get("state") == "waiting" and datetime.now(timezone.utc).timestamp() - recorder_status.stat().st_mtime > 120:
            data.update(stale=True, stale_detail="latest recorder receipt is stale; inspect the retained evidence")
    return data


