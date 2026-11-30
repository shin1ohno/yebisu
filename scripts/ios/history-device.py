#!/usr/bin/env python3
"""Coordinate a retained physical-iPad history measurement run."""

import argparse
import base64
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import sys
import tempfile
from datetime import datetime, timezone


def atomic_json(path, data):
    path = Path(path)
    fd, name = tempfile.mkstemp(prefix=".history-", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(data, stream, indent=2, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(name, path)
    finally:
        if os.path.exists(name):
            os.unlink(name)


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


def new_run(root, run_id=None):
    root.mkdir(parents=True, exist_ok=True)
    if run_id is None:
        run = Path(tempfile.mkdtemp(prefix="history-", dir=root))
    else:
        if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id):
            raise ValueError("invalid run identifier")
        run = root / run_id
        run.mkdir(mode=0o700)
    data = {"run_id": run.name, "phase": "created", "updated_at": datetime.now(timezone.utc).isoformat(),
            "pane_counts": [], "returns": 0, "owner_action": None,
            "failure": None}
    atomic_json(run / "run-status.json", data)
    return run


def capture_module():
    spec = importlib.util.spec_from_file_location("history_device_capture", Path(__file__).with_name("history_device_capture.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def bundle_module():
    spec = importlib.util.spec_from_file_location("history_device_bundle", Path(__file__).with_name("history_device_bundle.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def coordinator_module():
    spec = importlib.util.spec_from_file_location("history_device_coordinator", Path(__file__).with_name("history_device_coordinator.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def recorder_module():
    spec = importlib.util.spec_from_file_location("history_device_recorder", Path(__file__).with_name("history_device_recorder.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def allocated_core_status(run_dir, phase, allocation, hello_core_id, capture=None, runner=None):
    """Probe only the allocated namespace and invalidate any boot replacement."""
    if phase == "before-attach" and hello_core_id is not None: raise ValueError("pre-connect sample cannot claim an app hello")
    import subprocess
    import time
    capture = capture or capture_module()
    bundle = bundle_module()
    try:
        namespace = bundle.validate_host_namespace(allocation)
    except bundle.EvidenceError as error:
        raise ValueError(str(error)) from error
    if phase not in ("preflight", "before-attach", "after-fill", "after-returns") and not re.fullmatch(r"cleanup-[A-Za-z0-9_-]{1,64}-[0-9]{6}", phase):
        raise ValueError("invalid allocated core sample phase")
    run = Path(run_dir).resolve(strict=True)
    receipt = run / f"core-status-{phase}-receipt.json"
    raw = run / f"core-status-{phase}.json"
    if (run / "core-invalidation.json").exists():
        raise ValueError("allocated core was invalidated; automatic retry is forbidden")
    if receipt.exists() or raw.exists():
        raise ValueError("refuse to reuse allocated core status")
    expected = namespace["expected_host_core"]
    start_wall = time.time_ns() // 1_000_000
    start_mono = time.monotonic_ns() // 1_000_000
    if phase != "preflight":
        with (run / "core-status-preflight-receipt.json").open(encoding="utf-8") as stream:
            baseline = json.load(stream)
        if baseline.get("complete") is not True or not isinstance(baseline.get("identity"), dict):
            raise ValueError("preflight core identity is missing")
        expected = dict(baseline["identity"], elapsed_ms=max(0, start_mono - baseline["monotonic_start_ms"]))
    command = ["python3", "-I", "-B", "-c", bundle.HOST_CORE_PROBE,
               namespace["host_run_dir"], namespace["host_runtime_dir"], namespace["host_state_dir"],
               namespace["host_socket"], namespace["core_session"], json.dumps(expected)]
    outcome = {"phase":phase, "complete":False, "error":None}
    try:
        output = capture.run_literal(allocation["host_exec_prefix"], command,
                                     run / f"core-status-{phase}-command.json", runner=runner or subprocess.run,
                                     timeout=180)
        probe = json.loads(output)
        atomic_json(raw, probe)
        if not isinstance(probe, dict) or probe.get("error") is not None or probe.get("connected") is not True:
            raise ValueError(f"allocated core probe failed: {probe.get('error') if isinstance(probe, dict) else 'invalid response'}")
        end_wall = time.time_ns() // 1_000_000
        end_mono = time.monotonic_ns() // 1_000_000
        identity = capture.core_identity(probe["status"], (start_wall + end_wall) // 2, hello_core_id)
        identity["core_id"] = identity["core_id"].lower()
        identity["holder_instance"] = identity["holder_instance"].lower()
        if phase != "preflight":
            capture.check_core_continuity(expected, identity, expected["elapsed_ms"])
        outcome.update(complete=True, identity=identity, hello_verified=hello_core_id is not None,
                       wall_start_ms=start_wall, wall_end_ms=end_wall,
                       monotonic_start_ms=start_mono, monotonic_end_ms=end_mono)
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
        atomic_json(run / "core-invalidation.json", {"phase":phase, "error":str(error), "resume_allowed":False})
        if (run / "run-status.json").is_file():
            state = status(run)
            state.update(phase="incomplete", failure=f"core invalidated at {phase}: {error}",
                         owner_action="wait for the controller; do not continue the run",
                         updated_at=datetime.now(timezone.utc).isoformat())
            atomic_json(run / "run-status.json", state)
    atomic_json(receipt, outcome)
    if not outcome["complete"]:
        raise ValueError(outcome["error"])
    return outcome


def validate_allocation(value, capture=None):
    """Check controller-supplied identities and literal host/device routing."""
    capture = capture or capture_module()
    if not isinstance(value, dict):
        raise ValueError("allocation is not an object")
    # Two hours matches the maximum lifetime of the owned host fixture.
    if type(value.get("recorder_time_limit")) is not int or not 1 <= value["recorder_time_limit"] <= 7200:
        raise ValueError("recorder_time_limit must be an integer between 1 and 7200 seconds")
    reserve = value.get("post_gate_reserve")
    if type(reserve) is not int or not 600 <= reserve <= 7200 or value["recorder_time_limit"] + reserve + 60 > 14400:
        raise ValueError("post_gate_reserve or derived fixture lifetime is invalid")
    run_id = value.get("run_id")
    if not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id):
        raise ValueError("invalid allocated run identifier")
    for field in ("host", "core_session", "device", "device_run_dir", "host_run_dir"):
        if not isinstance(value.get(field), str) or not value[field] or "\x00" in value[field]:
            raise ValueError(f"missing or invalid allocation {field}")
    for field in ("expected_app_sha", "expected_fork_sha"):
        if not isinstance(value.get(field), str) or not re.fullmatch(r"[0-9a-f]{40}", value[field]):
            raise ValueError(f"missing or invalid allocation {field}")
    for field in ("host_exec_prefix", "device_exec_prefix", "device_run_prefix",
                  "device_read_prefix", "device_kill_prefix", "device_status_prefix", "device_remove_prefix"):
        prefix = value.get(field)
        if not isinstance(prefix, list):
            raise ValueError(f"missing allocation {field}")
        try:
            capture.literal_argv(prefix, ["true"])
        except capture.CaptureError as error:
            raise ValueError(f"invalid allocation {field}: {error}") from error
    machine = value.get("device_machine")
    if not isinstance(machine, str) or "\x00" in machine:
        raise ValueError("device_machine must be explicitly provided")
    remote = bool(value["device_exec_prefix"])
    if remote != bool(machine):
        raise ValueError("device_machine and device execution location disagree")
    recorder_fields = ("device_run_prefix", "device_read_prefix", "device_kill_prefix", "device_status_prefix", "device_remove_prefix")
    if remote and any(not value[field] for field in recorder_fields):
        raise ValueError("remote recorder requires run, read, kill, status and remove prefixes")
    if remote and (value["device_read_prefix"] != ["hc", "read"]
                   or value["device_status_prefix"] != ["hc", "get", "--json"]
                   or value["device_remove_prefix"] != ["hc", "rm", "--json"]):
        raise ValueError("remote recorder status and removal commands must not signal")
    if remote:
        recorder = recorder_module()
        try:
            recorder.require_remote_prefix(value["device_run_prefix"], machine)
        except recorder.CaptureError as error:
            raise ValueError(str(error)) from error
    if not remote and any(value[field] for field in recorder_fields):
        raise ValueError("local recorder must use local process ownership")
    device_dir = Path(value["device_run_dir"])
    host_dir = Path(value["host_run_dir"])
    if (not device_dir.is_absolute() or ".." in device_dir.parts
            or tuple(device_dir.parts[-3:]) != ("target", "history-runs", run_id)
            or not host_dir.is_absolute() or ".." in host_dir.parts or host_dir.name != run_id):
        raise ValueError("allocated run directory is unsafe")
    return dict(value)


def prepare_coordinator(run_dir, allocation, capture=None):
    """Retain an explicit allocation in a new or already-owned run directory."""
    capture = capture or capture_module()
    manifest = validate_allocation(allocation, capture)
    run = Path(run_dir)
    if run.is_symlink():
        raise ValueError("coordinator run directory cannot be a symlink")
    resolved = run.resolve(strict=False)
    if not manifest["host_exec_prefix"] and Path(manifest["host_run_dir"]).resolve(strict=False) != resolved:
        raise ValueError("local host run directory differs from coordinator directory")
    if not manifest["device_exec_prefix"] and Path(manifest["device_run_dir"]).resolve(strict=False) != resolved:
        raise ValueError("local device run directory differs from coordinator directory")
    if run.exists():
        if not run.is_dir():
            raise ValueError("coordinator run path is not a directory")
        existing = run / "run-status.json"
        if existing.exists():
            data = status(run)
            if data.get("run_id") != manifest["run_id"]:
                raise ValueError("coordinator run does not match allocation")
        elif any(run.iterdir()):
            raise ValueError("coordinator run directory is not empty or owned")
    else:
        run.mkdir(mode=0o700, parents=True)
    run = run.resolve(strict=True)
    metadata = run.stat()
    if metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        raise ValueError("coordinator run directory must be owner-only")
    destination = run / "manifest.json"
    if destination.exists():
        raise ValueError("refuse to reuse an allocation manifest")
    atomic_json(destination, manifest)
    data = {"run_id": manifest["run_id"], "phase": "incomplete",
            "updated_at": datetime.now(timezone.utc).isoformat(), "pane_counts": [], "returns": 0,
            "owner_action": "wait for the controller; preflight collectors are not yet wired",
            "failure": "physical preflight and calibrated collectors are pending"}
    atomic_json(run / "run-status.json", data)
    return run, data


def bootstrap_preflight(run_dir, allocation, capture=None):
    """Read the allocated core and pull the owner's retained install evidence."""
    capture = capture or capture_module()
    manifest = validate_allocation(allocation, capture)
    run = Path(run_dir).resolve(strict=True)
    try:
        with (run / "manifest.json").open(encoding="utf-8") as stream:
            retained = json.load(stream)
    except (OSError, ValueError) as error:
        raise ValueError(f"retained allocation is unavailable: {error}") from error
    if retained != manifest:
        raise ValueError("allocation differs from the retained manifest")
    outcome_path = run / "bootstrap-status.json"
    if outcome_path.exists():
        raise ValueError("refuse to reuse bootstrap evidence")
    outcome = {"complete": False, "error": None}
    data = status(run)
    data.update(phase="collecting", updated_at=datetime.now(timezone.utc).isoformat(),
                failure=None, owner_action="wait for read-only preflight")
    atomic_json(run / "run-status.json", data)
    try:
        capture.verify_literal_prefix(manifest["host_exec_prefix"], run / "host-prefix.json")
        capture.verify_literal_prefix(manifest["device_exec_prefix"], run / "device-prefix.json")
        core = allocated_core_status(run, "preflight", manifest, None, capture)
        config = capture.collect_host_config(run, manifest["host_exec_prefix"], core["identity"]["pid"], phase="before-attach")
        if config["pid"] != core["identity"]["pid"]:
            raise ValueError("host config PID does not match allocated core")
        remote = Path(manifest["device_run_dir"])
        pulled = run / "device-evidence"
        names = ("devices.json", "device-selection.json", "build/build-signed.json", "build-status.json", "install.json", "install-status.json")
        for name in names:
            capture.pull_text(run, remote / name, pulled / name, manifest["device_machine"], manifest["device_exec_prefix"])
        def read(name):
            with (pulled / name).open(encoding="utf-8") as stream:
                value = json.load(stream)
            if not isinstance(value, dict):
                raise ValueError(f"{name} is not an object")
            return value
        listing = read("devices.json")
        selected, signed = read("device-selection.json"), read("build/build-signed.json")
        build, installed, install = read("build-status.json"), read("install.json"), read("install-status.json")
        reader = capture.device_reader()
        if listing.get("error") is not None or not isinstance(listing.get("info"), dict) or listing["info"].get("outcome") != "success":
            raise ValueError("device listing does not confirm success")
        try:
            device = reader.resolve(listing, manifest["device"])
        except reader.Unresolved as error:
            raise ValueError(f"selected device cannot be resolved: {error}") from error
        if device != selected.get("device"):
            raise ValueError("selected device differs from the retained listing")
        app = signed.get("app")
        if (selected.get("complete") is not True or not isinstance(device, dict)
                or device.get("type") != "iPad" or not device.get("identifier") or not device.get("udid")
                or manifest["device"] not in (device.get("name"), device.get("identifier"), device.get("udid"))):
            raise ValueError("selected physical device does not match allocation")
        if (build.get("complete") is not True or install.get("complete") is not True
                or build.get("app") != app or build.get("app_sha") != signed.get("app_sha")
                or build.get("fork_revision") != signed.get("fork_revision")
                or not isinstance(app, str) or Path(app) != remote / "target/aarch64-apple-ios/release/yebisu.app"
                or signed.get("bundle_id") != "com.shin1ohno.yebisu" or signed.get("target") != "aarch64-apple-ios"
                or signed.get("app_sha") != manifest["expected_app_sha"]
                or signed.get("fork_revision") != manifest["expected_fork_sha"]):
            raise ValueError("signed build identity does not match allocation")
        for field in ("executable_sha256", "plist_sha256"):
            if not isinstance(signed.get(field), str) or not re.fullmatch(r"[0-9a-f]{64}", signed[field]):
                raise ValueError(f"signed build lacks {field}")
        if not isinstance(signed.get("macho_uuid"), str) or not re.fullmatch(r"[0-9A-Fa-f-]{36}", signed["macho_uuid"]):
            raise ValueError("signed build lacks Mach-O UUID")
        identifiers = list(reader.find_values(installed.get("result", {}), "launchServicesIdentifier"))
        if len(identifiers) != 1 or not isinstance(identifiers[0], str) or not identifiers[0]:
            raise ValueError("install receipt lacks a unique launch identifier")
        expected_install = ["xcrun", "devicectl", "device", "install", "app", "--device", device["identifier"],
                            app, "--json-output", str(remote / "install.json")]
        if (install.get("argv") != expected_install or type(install.get("exit_code")) is not int or install["exit_code"] != 0
                or installed.get("error") is not None or not isinstance(installed.get("info"), dict)
                or installed["info"].get("outcome") != "success"):
            raise ValueError("install receipt does not match the selected build and device")
        fresh_path = remote / "preflight-devices.json"
        check_new = "import os,sys;sys.exit(1 if os.path.lexists(sys.argv[1]) else 0)"
        capture.run_literal(manifest["device_exec_prefix"],
                            ["python3", "-I", "-B", "-c", check_new, str(fresh_path)],
                            run / "device-list-new-path-command.json")
        capture.run_literal(manifest["device_exec_prefix"],
                            ["xcrun", "devicectl", "list", "devices", "--json-output", str(fresh_path)],
                            run / "device-list-command.json")
        fresh_destination = pulled / "preflight-devices.json"
        capture.pull_text(run, fresh_path, fresh_destination, manifest["device_machine"], manifest["device_exec_prefix"])
        fresh = read("preflight-devices.json")
        if fresh.get("error") is not None or not isinstance(fresh.get("info"), dict) or fresh["info"].get("outcome") != "success":
            raise ValueError("fresh device listing does not confirm success")
        try:
            current = reader.resolve(fresh, manifest["device"])
        except reader.Unresolved as error:
            raise ValueError(f"current device cannot be resolved: {error}") from error
        if any(current.get(field) != device.get(field) for field in ("identifier", "udid")):
            raise ValueError("current device identifiers differ from installed device")
        xctrace = capture.run_literal(manifest["device_exec_prefix"], ["xcrun", "xctrace", "list", "devices"],
                                      run / "xctrace-devices-command.json")
        capture.check_listed_readiness(current, xctrace)
        inventory = capture.inventory_binary_directory(run, app, "app", manifest["device_exec_prefix"])
        files = inventory.get("files") if isinstance(inventory, dict) else None
        if not isinstance(files, list):
            raise ValueError("signed app inventory is missing")
        for name, field in (("yebisu", "executable_sha256"), ("Info.plist", "plist_sha256")):
            matches = [item for item in files if isinstance(item, dict) and item.get("path") == name]
            if len(matches) != 1 or matches[0].get("sha256") != signed[field]:
                raise ValueError(f"signed app inventory differs for {name}")
        outcome.update(complete=True, core=core["identity"], host_config=config, device=device,
                       app=app, app_inventory=inventory, error=None)
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
    atomic_json(outcome_path, outcome)
    data = status(run)
    data.update(phase="incomplete", updated_at=datetime.now(timezone.utc).isoformat(),
                failure=("physical calibration samples are pending" if outcome["complete"] else outcome["error"]),
                owner_action="wait for the controller; do not connect the target yet")
    atomic_json(run / "run-status.json", data)
    if not outcome["complete"]:
        raise ValueError(outcome["error"])
    return outcome


def app_manifest(allocation):
    return coordinator_module().app_manifest(allocation, validate_allocation)


def matrix_cases(primary):
    return coordinator_module().matrix_cases(primary, validate_allocation)


def validate_app_manifest(manifest):
    return coordinator_module().validate_app_manifest(manifest)


def device_calibration_preflight(run_dir, device, manifest, capture=None):
    """Capture an owner-installed app's initial device evidence once, without running the gate."""
    capture = capture or capture_module()
    manifest = validate_app_manifest(manifest)
    if not isinstance(device, str) or not device or len(device) > 1024 or any(ord(char) < 32 for char in device):
        raise ValueError("invalid selected device identifier")
    run = Path(run_dir).resolve(strict=True)
    metadata = run.stat()
    if metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        raise ValueError("device run directory must be owner-only")
    if tuple(run.parts[-3:]) != ("target", "history-runs", manifest["run_id"]):
        raise ValueError("device preflight run directory does not match manifest")
    status_path = run / "device-preflight-status.json"
    manifest_path = run / "app-manifest.json"
    if status_path.exists() or manifest_path.exists():
        raise ValueError("refuse to reuse device preflight")
    atomic_json(manifest_path, manifest)
    outcome = {"capture_complete": False, "calibrated": False, "error": None,
               "pending": ["Activity Monitor memory export", "process listing mapping",
                           "systemCrashLogs inventory mapping", "device crash report mapping"]}
    try:
        launch = capture.launch_app(run, device, manifest)
        initial = capture.collect_preflight(run, device, manifest["run_id"], launch["pid"])
        outcome.update(capture_complete=True, launch=launch, preflight=initial)
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError) as error:
        outcome["error"] = str(error)
    atomic_json(status_path, outcome)
    if not outcome["capture_complete"]:
        raise ValueError(outcome["error"])
    return outcome


def device_calibration_trace(run_dir, capture=None):
    """Capture a bounded idle trace only after real process identity calibration."""
    capture = capture or capture_module()
    run = Path(run_dir).resolve(strict=True)
    try:
        with (run / "device-preflight-status.json").open(encoding="utf-8") as stream:
            preflight = json.load(stream)
        with (run / "launch-status.json").open(encoding="utf-8") as stream:
            launch = json.load(stream)
        with (run / "process-identity.json").open(encoding="utf-8") as stream:
            identity = json.load(stream)
        with (run / "device-selection.json").open(encoding="utf-8") as stream:
            selection = json.load(stream)
        device = selection["device"]
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise ValueError(f"calibration identity evidence is unavailable: {error}") from error
    pid = launch.get("pid") if isinstance(launch, dict) else None
    if (not isinstance(preflight, dict) or preflight.get("capture_complete") is not True
            or not isinstance(launch, dict) or launch.get("complete") is not True or type(pid) is not int or pid <= 0
            or not isinstance(selection, dict) or selection.get("complete") is not True
            or not isinstance(device, dict) or device.get("type") != "iPad"
            or not isinstance(device.get("udid"), str) or not device["udid"]
            or not isinstance(identity, dict) or identity.get("calibrated") is not True or identity.get("pid") != pid
            or identity.get("device") != device.get("identifier")
            or identity.get("bundle_id") != "com.shin1ohno.yebisu" or identity.get("executable") != "yebisu"):
        raise ValueError("calibration needs verified owned process and physical device identity")
    try:
        return capture.calibration_trace(run, device["udid"], pid)
    except capture.CaptureError as error:
        raise ValueError(str(error)) from error


def device_history_snapshot(run_dir, index, capture=None):
    """Copy the current owned app writer after process identity is calibrated."""
    capture = capture or capture_module()
    run = Path(run_dir).resolve(strict=True)
    try:
        with (run / "app-manifest.json").open(encoding="utf-8") as stream:
            manifest = validate_app_manifest(json.load(stream))
        with (run / "device-selection.json").open(encoding="utf-8") as stream:
            selection = json.load(stream)
        with (run / "launch-status.json").open(encoding="utf-8") as stream:
            launch = json.load(stream)
        with (run / "process-identity.json").open(encoding="utf-8") as stream:
            identity = json.load(stream)
        device = selection["device"]
        pid = launch["pid"]
        if (not isinstance(selection, dict) or not isinstance(device, dict)
                or not isinstance(launch, dict) or not isinstance(identity, dict)
                or selection.get("complete") is not True or device.get("type") != "iPad"
                or launch.get("complete") is not True or type(pid) is not int or pid <= 0
                or identity.get("calibrated") is not True or identity.get("pid") != pid
                or identity.get("device") != device.get("identifier")
                or identity.get("bundle_id") != "com.shin1ohno.yebisu" or identity.get("executable") != "yebisu"):
            raise ValueError("snapshot needs verified owned process and selected physical device")
        return capture.snapshot_history(run, device["identifier"], manifest["run_id"], pid, index)
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError) as error:
        raise ValueError(str(error)) from error


def stage_host_fixture(run_dir, allocation, capture):
    """Install exactly this checkout's fixture into the allocated owned directory."""
    source = Path(__file__).with_name("history-fixture.py").read_bytes()
    if not source or len(source) > 1024 * 1024:
        raise ValueError("fixture source is empty or too large")
    digest = hashlib.sha256(source).hexdigest()
    destination = Path(allocation["host_run_dir"]) / "history-fixture.py"
    code = """import base64,hashlib,os,stat,sys
p=sys.argv[1]
parent=os.stat(os.path.dirname(p),follow_symlinks=False)
if not stat.S_ISDIR(parent.st_mode) or parent.st_uid != os.getuid() or parent.st_mode & 0o077:
    raise ValueError('fixture directory must be owner-only')
data=base64.b64decode(sys.argv[2],validate=True)
fd=os.open(p,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
with os.fdopen(fd,'wb') as stream:
    stream.write(data)
    stream.flush()
    os.fsync(stream.fileno())
with open(p,'rb') as stream:
    print(hashlib.sha256(stream.read()).hexdigest())
"""
    output = capture.run_literal(allocation["host_exec_prefix"],
                                 ["python3", "-I", "-B", "-c", code, str(destination),
                                  base64.b64encode(source).decode("ascii")],
                                 Path(run_dir) / "host-fixture-stage.json")
    if output.strip() != digest:
        raise ValueError("staged host fixture digest mismatch")
    return digest


def start_calibration_preflight(run_dir, capture=None):
    """Invoke the installed checkout once and retain its still-uncalibrated evidence."""
    capture = capture or capture_module()
    run = Path(run_dir).resolve(strict=True)
    with (run / "manifest.json").open(encoding="utf-8") as stream:
        allocation = validate_allocation(json.load(stream), capture)
    with (run / "bootstrap-status.json").open(encoding="utf-8") as stream:
        bootstrap = json.load(stream)
    if bootstrap.get("complete") is not True or not isinstance(bootstrap.get("device"), dict):
        raise ValueError("successful bootstrap is required before device preflight")
    outcome_path = run / "calibration-handoff.json"
    if outcome_path.exists():
        raise ValueError("refuse to reuse calibration handoff")
    outcome = {"capture_complete": False, "calibrated": False, "error": None}
    remote = Path(allocation["device_run_dir"])
    checkout = remote.parents[2]
    prefix = allocation["device_exec_prefix"]
    try:
        revision = capture.run_literal(prefix, ["git", "-C", str(checkout), "rev-parse", "HEAD"],
                                       run / "device-checkout-revision.json").strip()
        dirty = capture.run_literal(prefix, ["git", "-C", str(checkout), "status", "--porcelain"],
                                    run / "device-checkout-status.json")
        if revision != allocation["expected_app_sha"] or dirty.strip():
            raise ValueError("device checkout is dirty or differs from the installed build")
        committed_fixture = capture.run_literal(prefix,
            ["git", "-C", str(checkout), "show", f"{revision}:scripts/ios/history-fixture.py"],
            run / "device-fixture-source.json")
        outcome["fixture_sha256"] = stage_host_fixture(run, allocation, capture)
        if hashlib.sha256(committed_fixture.encode("utf-8")).hexdigest() != outcome["fixture_sha256"]:
            raise ValueError("staged host fixture differs from the installed source commit")
        manifest = app_manifest(allocation)
        command = ["python3", "-I", "-B", str(checkout / "scripts/ios/history-device.py"),
                   "device-preflight", "--run-dir", str(remote), "--device", bootstrap["device"]["identifier"],
                   "--manifest-json", json.dumps(manifest, separators=(",", ":"))]
        capture.run_literal(prefix, command, run / "device-preflight-command.json", timeout=600)
        evidence = run / "device-evidence"
        for name in ("app-manifest.json", "device-preflight-status.json", "launch.json", "launch-status.json", "preflight-status.json",
                     "processes-before.json", "crashes-before.json", "history-copy.json", "history-start.jsonl"):
            capture.pull_text(run, remote / name, evidence / name, allocation["device_machine"], prefix)
        with (evidence / "device-preflight-status.json").open(encoding="utf-8") as stream:
            retained = json.load(stream)
        with (evidence / "app-manifest.json").open(encoding="utf-8") as stream:
            retained_manifest = json.load(stream)
        if (retained_manifest != manifest or retained.get("capture_complete") is not True
                or retained.get("calibrated") is not False):
            raise ValueError("device preflight did not retain uncalibrated evidence")
        outcome["capture_complete"] = True
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
    atomic_json(outcome_path, outcome)
    state = status(run)
    state.update(phase="incomplete", updated_at=datetime.now(timezone.utc).isoformat(),
                 failure=outcome["error"] or "physical calibration samples are pending",
                 owner_action="wait for the controller; do not connect the target yet")
    atomic_json(run / "run-status.json", state)
    if not outcome["capture_complete"]:
        raise ValueError(outcome["error"])
    return outcome


def prepare_matrix_case(primary_dir, previous_dir, case_dir, device, manifest):
    return coordinator_module().prepare_matrix_case(primary_dir, previous_dir, case_dir, device, manifest, atomic_json)


def coordinate_matrix_case(run_dir, index, capture=None):
    """Prepare and launch one ordered case after the prior owned PID exited."""
    capture = capture or capture_module()
    run = Path(run_dir).resolve(strict=True)
    with (run / "manifest.json").open(encoding="utf-8") as stream:
        primary = validate_allocation(json.load(stream), capture)
    with (run / "bootstrap-status.json").open(encoding="utf-8") as stream:
        bootstrap = json.load(stream)
    if (type(index) is not int or not 1 <= index <= 5 or bootstrap.get("complete") is not True
            or not isinstance(bootstrap.get("device"), dict) or not bootstrap["device"].get("identifier")):
        raise ValueError("case index or initial device binding is invalid")
    device = bootstrap["device"]["identifier"]
    cases = matrix_cases(primary)
    chosen = cases[index - 1]
    previous = primary if index == 1 else cases[index - 2]["allocation"]
    case = chosen["allocation"]
    matrix_root = run / "matrix"
    matrix_root.mkdir(mode=0o700, exist_ok=True)
    matrix_metadata = matrix_root.lstat()
    if matrix_root.is_symlink() or matrix_metadata.st_uid != os.getuid() or matrix_metadata.st_mode & 0o077:
        raise ValueError("matrix coordinator directory must be owner-only")
    case_run = matrix_root / chosen["manifest"]["case_id"]
    case_run.mkdir(mode=0o700)
    outcome = {"case_id":chosen["manifest"]["case_id"], "run_id":case["run_id"], "preflight_capture_complete":False,
               "physical_result":"pending", "error":None}
    try:
        evidence = case_run / "previous"
        for name in ("launch-status.json", "planned-end.json"):
            capture.pull_text(case_run, Path(previous["device_run_dir"]) / name, evidence / name,
                              primary["device_machine"], primary["device_exec_prefix"])
        launch = json.loads((evidence / "launch-status.json").read_text(encoding="utf-8"))
        ended = json.loads((evidence / "planned-end.json").read_text(encoding="utf-8"))
        if (type(launch.get("pid")) is not int or launch["pid"] <= 0 or launch.get("complete") is not True
                or ended.get("pid") != launch["pid"] or ended.get("device") != device
                or ended.get("reason") != "post-inspection case transition"
                or ended.get("complete") is not True or ended.get("exit_observed") is not True):
            raise ValueError("previous owned process exit is not verified")
        checkout = Path(primary["device_run_dir"]).parents[2]
        prefix = primary["device_exec_prefix"]
        revision = capture.run_literal(prefix, ["git", "-C", str(checkout), "rev-parse", "HEAD"],
                                       case_run / "device-revision.json").strip()
        dirty = capture.run_literal(prefix, ["git", "-C", str(checkout), "status", "--porcelain"],
                                    case_run / "device-status.json")
        if revision != primary["expected_app_sha"] or dirty.strip():
            raise ValueError("device checkout is dirty or differs from installed build")
        committed = capture.run_literal(prefix, ["git", "-C", str(checkout), "show",
                                                  f"{revision}:scripts/ios/history-fixture.py"],
                                        case_run / "device-fixture-source.json")
        mkdir = "import os,sys;os.mkdir(sys.argv[1],0o700)"
        capture.run_literal(primary["host_exec_prefix"], ["python3", "-I", "-B", "-c", mkdir, case["host_run_dir"]],
                            case_run / "host-directory.json")
        digest = stage_host_fixture(case_run, case, capture)
        if digest != hashlib.sha256(committed.encode("utf-8")).hexdigest():
            raise ValueError("case fixture differs from installed source commit")
        command = ["python3", "-I", "-B", str(checkout / "scripts/ios/history-device.py"), "device-case",
                   "--primary-dir", primary["device_run_dir"], "--previous-dir", previous["device_run_dir"],
                   "--run-dir", case["device_run_dir"], "--device", device,
                   "--manifest-json", json.dumps(chosen["manifest"], separators=(",", ":"))]
        capture.run_literal(prefix, command, case_run / "device-case-command.json", timeout=600)
        for name in ("app-manifest.json", "case-status.json", "device-preflight-status.json", "launch.json", "launch-status.json",
                     "preflight-status.json", "processes-before.json", "crashes-before.json",
                     "history-copy.json", "history-start.jsonl"):
            capture.pull_text(case_run, Path(case["device_run_dir"]) / name, case_run / "device" / name,
                              primary["device_machine"], prefix)
        preflight = json.loads((case_run / "device/device-preflight-status.json").read_text(encoding="utf-8"))
        retained_manifest = json.loads((case_run / "device/app-manifest.json").read_text(encoding="utf-8"))
        if (retained_manifest != chosen["manifest"] or preflight.get("capture_complete") is not True
                or preflight.get("calibrated") is not False):
            raise ValueError("case preflight is missing or claims unverified calibration")
        outcome["preflight_capture_complete"] = True
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
    atomic_json(case_run / "coordinator-status.json", outcome)
    if not outcome["preflight_capture_complete"]:
        raise ValueError(outcome["error"])
    return outcome


def coordinate_snapshot(run_dir, index, capture=None):
    """Copy one consecutive device snapshot and independently validate its prefix."""
    capture = capture or capture_module()
    bundle = bundle_module()
    run = Path(run_dir).resolve(strict=True)
    if type(index) is not int or not 1 <= index <= 999999:
        raise ValueError("invalid snapshot index")
    with (run / "manifest.json").open(encoding="utf-8") as stream:
        allocation = validate_allocation(json.load(stream), capture)
    with (run / "device-evidence/launch-status.json").open(encoding="utf-8") as stream:
        launch = json.load(stream)
    pid = launch.get("pid") if isinstance(launch, dict) else None
    if type(pid) is not int or pid <= 0 or launch.get("complete") is not True:
        raise ValueError("owned app launch is not verified")
    root = run / "snapshots"
    root.mkdir(mode=0o700, exist_ok=True)
    metadata = root.lstat()
    if root.is_symlink() or metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        raise ValueError("snapshot directory must be owner-only")
    previous = run / "device-evidence/history-start.jsonl" if index == 1 else root / f"{index-1:06d}/history.jsonl"
    if not previous.is_file():
        raise ValueError("previous copied snapshot is missing")
    capture.parse_receipt_prefix(previous, allocation["run_id"], pid)
    destination = root / f"{index:06d}"
    destination.mkdir(mode=0o700)
    outcome = {"index":index, "complete":False, "last_sequence":None, "error":None}
    try:
        remote = Path(allocation["device_run_dir"])
        checkout = remote.parents[2]
        command = ["python3", "-I", "-B", str(checkout / "scripts/ios/history-device.py"),
                   "device-snapshot", "--run-dir", str(remote), "--index", str(index)]
        capture.run_literal(allocation["device_exec_prefix"], command, destination / "device-command.json")
        names = {f"history-snapshot-{index:06d}.jsonl":"history.jsonl",
                 f"history-snapshot-{index:06d}-copy.json":"copy.json",
                 f"history-snapshot-{index:06d}-status.json":"status.json"}
        for source, target in names.items():
            capture.pull_text(run, remote / source, destination / target,
                              allocation["device_machine"], allocation["device_exec_prefix"])
        snapshot_status = json.loads((destination / "status.json").read_text(encoding="utf-8"))
        records = capture.parse_receipt_prefix(destination / "history.jsonl", allocation["run_id"], pid)
        if any(row.get("kind") == "qa-background" for row in records):
            raise ValueError("app backgrounded during physical QA")
        if (not isinstance(snapshot_status, dict) or snapshot_status.get("complete") is not True or snapshot_status.get("index") != index
                or snapshot_status.get("last_sequence") != records[-1]["sequence"]
                or not (destination / "history.jsonl").read_bytes().startswith(previous.read_bytes())):
            raise ValueError("copied snapshot is incomplete, inconsistent, or rewritten")
        gate_records = capture.parse_completed_receipts(destination / "history.jsonl", allocation["run_id"], pid) if any(
            row.get("kind") == "run-end" for row in records) else records
        progress = bundle.observed_gate_progress(gate_records)
        state = status_for_snapshot(run, progress, allocation, destination, capture)
        atomic_json(run / "run-status.json", state)
        outcome.update(complete=True, last_sequence=records[-1]["sequence"])
    except (bundle.EvidenceError, capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
        state = status(run)
        state.update(phase="incomplete", failure=outcome["error"],
                     owner_action="wait for the controller to inspect the failed snapshot",
                     updated_at=datetime.now(timezone.utc).isoformat())
        atomic_json(run / "run-status.json", state)
    atomic_json(destination / "coordinator-status.json", outcome)
    if not outcome["complete"]:
        raise ValueError(outcome["error"])
    return outcome


def status_for_snapshot(run_dir, progress, allocation, destination, capture):
    run = Path(run_dir)
    readiness = run / "main-recorder-readiness.json"
    evidence = json.loads(readiness.read_text(encoding="utf-8")) if readiness.is_file() else None
    return coordinator_module().gate_owner_status(status(run), progress, coordinator_module().probe_gate_recorder(run, destination, allocation, evidence, capture), datetime.now(timezone.utc).isoformat())


def cleanup_fixtures(run_dir, allocation, manifest, capture=None, runner=None):
    """Clean only verified owned names in the allocated host namespace."""
    import subprocess
    import time
    capture = capture or capture_module()
    coordinator = coordinator_module()
    bundle = bundle_module()
    run = Path(run_dir).resolve(strict=True)
    allocation = validate_allocation(allocation, capture)
    namespace = bundle.validate_host_namespace(allocation)
    manifest = validate_app_manifest(manifest)
    allowed = [app_manifest(allocation), *(case["manifest"] for case in matrix_cases(allocation))]
    if manifest not in allowed:
        raise ValueError("fixture cleanup manifest is outside this allocation")
    path = run / f"fixture-cleanup-{manifest['run_id']}.json"
    if path.exists():
        raise ValueError("fixture cleanup was already attempted")
    outcome = {"run_id":manifest["run_id"], "complete":False, "cleaned":None, "error":None}
    atomic_json(path, outcome)
    serial = 0
    checks = 0
    def probe():
        nonlocal checks
        checks += 1
        return allocated_core_status(run, f"cleanup-{manifest['run_id']}-{checks:06d}", allocation,
                                     namespace["expected_host_core"]["core_id"], capture, runner)
    def cli(args):
        nonlocal serial
        serial += 1
        command = ["python3", "-I", "-B", "-c", coordinator.HOST_HC_COMMAND,
                   namespace["host_run_dir"], namespace["host_runtime_dir"], namespace["host_state_dir"],
                   namespace["host_socket"], namespace["core_session"], *args]
        output = capture.run_literal(allocation["host_exec_prefix"], command,
                                     run / f"fixture-cleanup-command-{manifest['run_id']}-{serial:06d}.json",
                                     runner=runner or subprocess.run, timeout=40)
        return json.loads(output)
    try:
        outcome["cleaned"] = coordinator.cleanup_owned_fixtures(manifest, probe, cli, time.sleep)
        outcome["complete"] = True
    except (bundle.EvidenceError, capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
    atomic_json(path, outcome)
    if not outcome["complete"]:
        raise ValueError(outcome["error"])
    return outcome


def owner_install(root, wanted, team, capture=None, run_id=None):
    """Prepare an owned run, build, and install once without launching."""
    capture = capture or capture_module()
    run = new_run(root, run_id)
    state = status(run)
    try:
        state.update(phase="selecting-device", updated_at=datetime.now(timezone.utc).isoformat())
        atomic_json(run / "run-status.json", state)
        selected = capture.select_device(run, wanted)
        state.update(phase="building", device=selected)
        atomic_json(run / "run-status.json", state)
        build = capture.build_app(run, Path(__file__).resolve().parents[2], team)
        state.update(phase="installing", app=build["app"], app_sha=build["app_sha"])
        atomic_json(run / "run-status.json", state)
        capture.install_app(run, selected["identifier"], build["app"])
        state.update(phase="installed", failure=None,
                     owner_action="wait for the controller; the calibration coordinator is not yet available")
    except (capture.CaptureError, OSError, ValueError, KeyError) as error:
        state.update(phase="failed", failure=str(error), owner_action="rerun the install step")
    state["updated_at"] = datetime.now(timezone.utc).isoformat()
    atomic_json(run / "run-status.json", state)
    return run, state


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    preflight = commands.add_parser("preflight")
    locations = preflight.add_mutually_exclusive_group(required=True)
    locations.add_argument("--root", type=Path)
    locations.add_argument("--run-dir", type=Path)
    preflight.add_argument("--allocation", type=Path)
    install = commands.add_parser("install")
    install.add_argument("--root", type=Path, required=True)
    install.add_argument("--run-id", required=True)
    install.add_argument("--device", default="M5")
    install.add_argument("--team", required=True)
    device_preflight = commands.add_parser("device-preflight")
    device_preflight.add_argument("--run-dir", type=Path, required=True)
    device_preflight.add_argument("--device", required=True)
    device_preflight.add_argument("--manifest-json", required=True)
    calibrate = commands.add_parser("device-calibration")
    calibrate.add_argument("--run-dir", type=Path, required=True)
    snapshot = commands.add_parser("device-snapshot")
    snapshot.add_argument("--run-dir", type=Path, required=True)
    snapshot.add_argument("--index", type=int, required=True)
    device_case = commands.add_parser("device-case")
    device_case.add_argument("--primary-dir", type=Path, required=True)
    device_case.add_argument("--previous-dir", type=Path, required=True)
    device_case.add_argument("--run-dir", type=Path, required=True)
    device_case.add_argument("--device", required=True)
    device_case.add_argument("--manifest-json", required=True)
    matrix_case = commands.add_parser("matrix-case")
    matrix_case.add_argument("--run-dir", type=Path, required=True)
    matrix_case.add_argument("--index", type=int, required=True)
    for name in ("run", "status", "collect", "validate"):
        command = commands.add_parser(name)
        command.add_argument("--run-dir", type=Path, required=True)
        if name == "collect":
            command.add_argument("--index", type=int, required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "device-snapshot":
            print(json.dumps(device_history_snapshot(args.run_dir, args.index), sort_keys=True))
            return 0
        if args.command == "device-calibration":
            print(json.dumps(device_calibration_trace(args.run_dir), sort_keys=True))
            return 0
        if args.command == "matrix-case":
            print(json.dumps(coordinate_matrix_case(args.run_dir, args.index), sort_keys=True))
            return 0
        if args.command == "device-case":
            manifest = json.loads(args.manifest_json)
            prepared = prepare_matrix_case(args.primary_dir, args.previous_dir, args.run_dir, args.device, manifest)
            preflight_data = device_calibration_preflight(args.run_dir, args.device, manifest)
            print(json.dumps({"prepared":prepared, "preflight":preflight_data}, sort_keys=True))
            return 0
        if args.command == "device-preflight":
            data = device_calibration_preflight(args.run_dir, args.device, json.loads(args.manifest_json))
            print(json.dumps(data, sort_keys=True))
            return 0
        if args.command == "install":
            run, data = owner_install(args.root, args.device, args.team, run_id=args.run_id)
            print(run)
            if data["phase"] != "installed":
                print(f"error: {data['failure']}", file=sys.stderr)
                return 1
            return 0
        if args.command == "preflight":
            if args.allocation is not None:
                if args.run_dir is None:
                    raise ValueError("an allocation requires --run-dir")
                with args.allocation.open(encoding="utf-8") as stream:
                    allocation = json.load(stream)
                run, data = prepare_coordinator(args.run_dir, allocation)
                data = bootstrap_preflight(run, allocation)
                print(run, file=sys.stderr)
                raise ValueError("physical calibration samples are pending")
            else:
                if args.root is None:
                    raise ValueError("--run-dir requires a controller allocation")
                run = new_run(args.root)
                data = status(run)
                data.update(phase="incomplete", failure="physical preflight is not implemented")
                atomic_json(run / "run-status.json", data)
            print(run, file=sys.stderr)
            raise ValueError(data["failure"])
        run = args.run_dir.resolve(strict=True)
        data = status(run)
        if args.command == "status":
            print(json.dumps(data, indent=2, sort_keys=True))
            return 0
        if args.command == "collect":
            print(json.dumps(coordinate_snapshot(run, args.index), sort_keys=True))
            return 0
        if args.command == "run" and (run / "manifest.json").is_file():
            start_calibration_preflight(run)
            raise ValueError("physical calibration samples are pending")
        message = ("physical run collector and real M5 calibration are pending; "
                   "no device action was performed")
        data.update(phase="incomplete", failure=message,
                    updated_at=datetime.now(timezone.utc).isoformat())
        atomic_json(run / "run-status.json", data)
        raise ValueError(message)
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
