#!/usr/bin/env python3
"""Coordinate a retained physical-iPad history measurement run."""

import argparse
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
    data["calibration_samples"] = calibration_status(run)
    install_status = run / "install-status.json"
    if install_status.is_file():
        with install_status.open(encoding="utf-8") as stream:
            install = json.load(stream)
        if not install.get("complete"):
            data.update(phase="incomplete", failure=install.get("error") or "install failed",
                        owner_action=install.get("owner_action") or "rerun the install step")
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
    data = {"phase": "created", "updated_at": datetime.now(timezone.utc).isoformat(),
            "pane_counts": [], "returns": 0, "owner_action": None,
            "failure": None}
    atomic_json(run / "run-status.json", data)
    return run


def capture_module():
    spec = importlib.util.spec_from_file_location("history_device_capture", Path(__file__).with_name("history_device_capture.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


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
                     owner_action="wait for automatic calibration before connecting")
    except (capture.CaptureError, OSError, ValueError, KeyError) as error:
        state.update(phase="failed", failure=str(error), owner_action="rerun the install step")
    state["updated_at"] = datetime.now(timezone.utc).isoformat()
    atomic_json(run / "run-status.json", state)
    return run, state


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    preflight = commands.add_parser("preflight")
    preflight.add_argument("--root", type=Path, required=True)
    install = commands.add_parser("install")
    install.add_argument("--root", type=Path, required=True)
    install.add_argument("--run-id", required=True)
    install.add_argument("--device", default="M5")
    install.add_argument("--team", required=True)
    for name in ("run", "status", "collect", "validate"):
        command = commands.add_parser(name)
        command.add_argument("--run-dir", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "install":
            print("error: calibration coordinator is not yet available; no device action was performed", file=sys.stderr)
            return 1
        if args.command == "preflight":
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
