"""Owned process execution and retained device evidence for history QA."""

import json
import os
from pathlib import Path
import subprocess
import tempfile


class CaptureError(Exception):
    """The requested observation could not be retained or verified."""


def atomic_json(path, data):
    fd, temporary = tempfile.mkstemp(prefix=".capture-", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(data, stream, indent=2, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def install_app(run_dir, device, app, runner=subprocess.run):
    """One install, preserving raw CoreDevice JSON and the process outcome."""
    run_dir = Path(run_dir).resolve(strict=True)
    app = Path(app).resolve(strict=True)
    if not run_dir.is_dir() or not app.is_dir() or app.suffix != ".app" or not device:
        raise CaptureError("invalid install inputs")
    receipt = run_dir / "install.json"
    status = run_dir / "install-status.json"
    if receipt.exists() or status.exists():
        raise CaptureError("refuse to reuse an install receipt")
    argv = ["xcrun", "devicectl", "device", "install", "app", "--device", device,
            str(app), "--json-output", str(receipt)]
    outcome = {"argv": argv, "exit_code": None, "complete": False,
               "error": None, "owner_action": "rerun the install step"}
    try:
        result = runner(argv, capture_output=True, text=True, timeout=600, check=False)
        outcome.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        if not receipt.is_file():
            raise CaptureError(f"device install exited {result.returncode}; did not retain JSON")
        with receipt.open(encoding="utf-8") as stream:
            document = json.load(stream)
        if not isinstance(document, dict):
            raise CaptureError("device install JSON is not an object")
        if document.get("error") is not None:
            detail = document["error"]
            code = detail.get("code") if isinstance(detail, dict) else None
            raise CaptureError(f"device install exited {result.returncode}; CoreDevice error {code}")
        if result.returncode != 0:
            raise CaptureError(f"device install exited {result.returncode}")
        info = document.get("info")
        if not isinstance(info, dict) or info.get("outcome") != "success":
            raise CaptureError("device install JSON does not confirm success")
        outcome.update(complete=True, owner_action=None)
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome
