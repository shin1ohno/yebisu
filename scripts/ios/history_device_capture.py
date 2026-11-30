"""Owned process execution and retained device evidence for history QA."""

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import tempfile
import time


class CaptureError(Exception):
    """The requested observation could not be retained or verified."""


def xctrace_online(output, udid):
    """Require the selected hardware identifier in xctrace's online section."""
    section = None
    matches = []
    for line in output.splitlines():
        stripped = line.strip()
        if stripped.startswith("== ") and stripped.endswith(" =="):
            section = stripped[3:-3]
        elif stripped.endswith(f"({udid})"):
            matches.append(section)
    if matches != ["Devices"]:
        raise CaptureError("selected physical device is not uniquely online in xctrace")


def check_listed_readiness(device, xctrace_output):
    """Reject observed blockers; process and copy probes still have to pass."""
    if device.get("ddi_available") is not True:
        raise CaptureError("developer disk image services are unavailable; connect and unlock the device")
    states = (device.get("connection_state"), device.get("tunnel"))
    if any(not state or state in ("disconnected", "unavailable") for state in states):
        raise CaptureError("device connection or tunnel is not connected; connect and unlock the device")
    xctrace_online(xctrace_output, device["udid"])


def parse_receipt_prefix(path, run_id, pid):
    """Accept only complete, ordered records from one actual app launch."""
    path = Path(path)
    if path.stat().st_size > 16 * 1024 * 1024:
        raise CaptureError("history receipt exceeds size limit")
    raw = path.read_bytes()
    if not raw or not raw.endswith(b"\n"):
        raise CaptureError("history receipt is empty or truncated")
    records = []
    for index, line in enumerate(raw.splitlines(), 1):
        try:
            record = json.loads(line)
        except (ValueError, UnicodeDecodeError) as error:
            raise CaptureError("history receipt contains invalid JSON") from error
        if not isinstance(record, dict):
            raise CaptureError("history receipt record is not an object")
        if record.get("kind") in ("observation-dropped", "observation-limit"):
            raise CaptureError("history observation records were dropped or limited")
        sequence = record.get("sequence")
        if record.get("run_id") != run_id or type(sequence) is not int or sequence != index:
            raise CaptureError("history receipt run or sequence mismatch")
        if type(record.get("pid")) is not int or record["pid"] != pid:
            raise CaptureError("history receipt PID mismatch")
        records.append(record)
    start = records[0]
    if (start.get("kind") != "run-start" or start.get("history_attached") is not False
            or not isinstance(start.get("launch_id"), str) or not start["launch_id"]):
        raise CaptureError("invalid disconnected run-start receipt")
    if any(record.get("launch_id") != start["launch_id"] for record in records):
        raise CaptureError("history receipt mixes launch identifiers")
    return records


def check_start_identity(start, signed):
    identity = start.get("identity")
    if not isinstance(identity, dict) or not isinstance(signed, dict):
        raise CaptureError("run-start lacks signed bundle identity")
    for field in ("bundle_id", "app_sha", "fork_revision"):
        if not isinstance(signed.get(field), str) or not signed[field] or identity.get(field) != signed[field]:
            raise CaptureError(f"run-start {field} differs from signed build")
    if identity.get("target") != "aarch64-apple-ios" or start.get("architecture") != "aarch64":
        raise CaptureError("run-start is not a physical arm64 build")
    if start.get("pointer_bits") != 64:
        raise CaptureError("run-start pointer width is not 64 bits")
    for field in ("cell_bytes", "row_bytes"):
        if type(start.get(field)) is not int or start[field] <= 0:
            raise CaptureError(f"run-start lacks measured {field}")


def core_identity(document, wall_ms, hello_core_id):
    """Bind a host server.status sample to the app's permanent core ID."""
    if not isinstance(document, dict):
        raise CaptureError("core status is not an object")
    core, holder = document.get("core"), document.get("holder")
    if not isinstance(core, dict) or not isinstance(holder, dict):
        raise CaptureError("core status is missing core or holder")
    core_id, pid, uptime, instance = core.get("id"), document.get("pid"), document.get("uptime_ms"), holder.get("instance")
    if (not isinstance(core_id, str) or not core_id or (hello_core_id is not None and core_id != hello_core_id)
            or type(pid) is not int or pid <= 0 or type(uptime) is not int or uptime < 0
            or not isinstance(instance, str) or not instance or holder.get("current") is not True
            or type(wall_ms) is not int or wall_ms < uptime):
        raise CaptureError("core status identity is missing, invalid, or differs from app hello")
    return {"core_id": core_id, "pid": pid, "holder_instance": instance,
            "uptime_ms": uptime, "started_ms": ((wall_ms - uptime) // 1000) * 1000}


def check_core_continuity(first, later, elapsed_ms):
    if (later["core_id"] != first["core_id"] or later["pid"] != first["pid"]
            or later["holder_instance"] != first["holder_instance"]
            or type(elapsed_ms) is not int or elapsed_ms < 0 or later["uptime_ms"] < elapsed_ms
            or later["uptime_ms"] < first["uptime_ms"]):
        raise CaptureError("core restarted or boot identity changed")


def collect_core_status(run_dir, phase, argv, hello_core_id, runner=subprocess.run):
    """Run the controller-allocated exact argv once and retain unmodified output."""
    run_dir = Path(run_dir).resolve(strict=True)
    if phase not in ("preflight", "before-attach", "after-fill", "after-returns"):
        raise CaptureError("invalid core status phase")
    if not isinstance(argv, list) or not argv or any(not isinstance(arg, str) or not arg for arg in argv):
        raise CaptureError("core status command must be a nonempty argv")
    raw, status = run_dir / f"core-status-{phase}.json", run_dir / f"core-status-{phase}-receipt.json"
    if raw.exists() or status.exists():
        raise CaptureError("refuse to reuse core status output")
    start_wall, start_mono = time.time_ns() // 1_000_000, time.monotonic_ns() // 1_000_000
    outcome = {"phase": phase, "argv": argv, "exit_code": None, "complete": False, "error": None}
    try:
        result = runner(argv, capture_output=True, text=True, timeout=60, check=False)
        end_wall, end_mono = time.time_ns() // 1_000_000, time.monotonic_ns() // 1_000_000
        with raw.open("x", encoding="utf-8") as stream:
            stream.write(result.stdout)
        outcome.update(exit_code=result.returncode, stderr=result.stderr, wall_start_ms=start_wall,
                       wall_end_ms=end_wall, monotonic_start_ms=start_mono, monotonic_end_ms=end_mono)
        if result.returncode != 0:
            raise CaptureError(f"core status command exited {result.returncode}")
        document = json.loads(result.stdout)
        identity = core_identity(document, (start_wall + end_wall) // 2, hello_core_id)
        outcome.update(complete=True, identity=identity, hello_verified=hello_core_id is not None)
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome


def device_reader():
    spec = importlib.util.spec_from_file_location("history_devicectl", Path(__file__).with_name("devicectl.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def literal_argv(prefix, command):
    if (not isinstance(prefix, list) or not isinstance(command, list) or not command
            or any(not isinstance(arg, str) or not arg or "\x00" in arg for arg in prefix + command)):
        raise CaptureError("command and prefix must be argv lists of nonempty strings")
    if prefix and Path(prefix[0]).name.lower() in ("ssh", "ssh.exe"):
        raise CaptureError("ssh prefixes do not preserve literal argv")
    return prefix + command


def run_literal(prefix, command, receipt_path, runner=subprocess.run):
    """Keep one wrapper invocation's output and return only on zero exit."""
    argv = literal_argv(prefix, command)
    receipt_path = Path(receipt_path)
    if receipt_path.exists():
        raise CaptureError("refuse to reuse wrapper receipt")
    outcome = {"argv": argv, "exit_code": None, "stdout": "", "stderr": "", "error": None}
    try:
        result = runner(argv, capture_output=True, text=True, timeout=120, check=False)
        outcome.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        if result.returncode != 0:
            raise CaptureError(f"wrapper command exited {result.returncode}")
    except (CaptureError, OSError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(receipt_path, outcome)
    if outcome["error"] is not None:
        raise CaptureError(outcome["error"])
    return outcome["stdout"]


def verify_literal_prefix(prefix, receipt_path, runner=subprocess.run):
    """Exercise the supplied wrapper with harmless shell metacharacter arguments."""
    probe = ["space value", "single'quote", 'double"quote', "semi;colon", "dollar$literal"]
    code = "import json,sys;print(json.dumps(sys.argv[1:]))"
    output = run_literal(prefix, ["python3", "-I", "-B", "-c", code, *probe], receipt_path, runner=runner)
    try:
        actual = json.loads(output)
    except ValueError as error:
        raise CaptureError("wrapper probe did not return JSON") from error
    if actual != probe:
        raise CaptureError("wrapper changed argument values")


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


def select_device(run_dir, wanted, runner=subprocess.run):
    """Retain the actual listing and resolve one paired physical iOS device."""
    run_dir = Path(run_dir).resolve(strict=True)
    listing = run_dir / "devices.json"
    status = run_dir / "device-selection.json"
    if listing.exists() or status.exists():
        raise CaptureError("refuse to reuse device selection")
    argv = ["xcrun", "devicectl", "list", "devices", "--json-output", str(listing)]
    outcome = {"argv": argv, "exit_code": None, "complete": False, "error": None}
    try:
        result = runner(argv, capture_output=True, text=True, timeout=60, check=False)
        outcome.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        if result.returncode != 0 or not listing.is_file():
            raise CaptureError(f"device listing failed or is missing (exit {result.returncode})")
        with listing.open(encoding="utf-8") as stream:
            document = json.load(stream)
        if not isinstance(document, dict) or document.get("error") is not None:
            raise CaptureError("device listing contains an error")
        info = document.get("info")
        if not isinstance(info, dict) or info.get("outcome") != "success":
            raise CaptureError("device listing JSON does not confirm success")
        reader = device_reader()
        try:
            selected = reader.resolve(document, wanted)
        except reader.Unresolved as error:
            raise CaptureError(str(error)) from error
        outcome.update(complete=True, device=selected)
    except (CaptureError, OSError, ValueError, TypeError, AttributeError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome["device"]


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


def build_app(run_dir, source, team, runner=subprocess.run):
    """Build once into an isolated target and validate the signed build receipt."""
    run_dir = Path(run_dir).resolve(strict=True)
    source = Path(source).resolve(strict=True)
    if not run_dir.is_dir() or (run_dir.is_relative_to(source)
                                and not run_dir.is_relative_to(source / "target/history-runs")):
        raise CaptureError("build run directory must be outside source inputs")
    if run_dir.stat().st_dev != source.stat().st_dev:
        raise CaptureError("build run directory is outside the guarded filesystem")
    if not re.fullmatch(r"[A-Z0-9]{10}", team):
        raise CaptureError("invalid signing team")
    evidence = run_dir / "build"
    target = run_dir / "target"
    if evidence.exists() or target.exists():
        raise CaptureError("refuse to reuse build inputs")
    evidence.mkdir()
    target.mkdir()
    argv = ["bash", str(source / "scripts/ios/bundle.sh"), "--package", "yebisu",
            "--bin", "yebisu", "--target", "aarch64-apple-ios", "--release",
            "--bundle-id", "com.shin1ohno.yebisu", "--team", team]
    env = {**os.environ, "YEBISU_HISTORY_BUILD_DIR": str(evidence), "CARGO_TARGET_DIR": str(target)}
    outcome = {"argv": argv, "exit_code": None, "complete": False, "error": None}
    try:
        result = runner(argv, cwd=source, env=env, capture_output=True, text=True,
                        timeout=3600, check=False)
        outcome.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        if result.returncode != 0:
            raise CaptureError(f"device build exited {result.returncode}")
        output = result.stdout.strip().splitlines()
        if not output:
            raise CaptureError("device build returned no app path")
        app = Path(output[-1]).resolve(strict=True)
        if not app.is_relative_to(target) or app.name != "yebisu.app":
            raise CaptureError("device build returned an unexpected app path")
        with (evidence / "build-signed.json").open(encoding="utf-8") as stream:
            signed = json.load(stream)
        if signed.get("app") != str(app) or signed.get("bundle_id") != "com.shin1ohno.yebisu":
            raise CaptureError("signed build receipt names another app")
        executable, plist = app / "yebisu", app / "Info.plist"
        if (hashlib.sha256(executable.read_bytes()).hexdigest() != signed.get("executable_sha256")
                or hashlib.sha256(plist.read_bytes()).hexdigest() != signed.get("plist_sha256")):
            raise CaptureError("signed bundle differs from build receipt")
        with plist.open("rb") as stream:
            info = plistlib.load(stream)
        if (info.get("CFBundleIdentifier") != "com.shin1ohno.yebisu"
                or info.get("YebisuHistoryBuildTarget") != "aarch64-apple-ios"
                or info.get("YebisuHistoryGitSHA") != signed.get("app_sha")
                or info.get("YebisuHistoryForkRevision") != signed.get("fork_revision")):
            raise CaptureError("signed bundle metadata differs from build receipt")
        outcome.update(complete=True, app=str(app), app_sha=signed["app_sha"],
                       fork_revision=signed["fork_revision"])
    except (CaptureError, OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(run_dir / "build-status.json", outcome)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome


def calibration_trace(run_dir, hardware_udid, pid, runner=subprocess.run):
    """Retain an idle Activity Monitor capture and its actual table of contents."""
    run_dir = Path(run_dir).resolve(strict=True)
    trace = run_dir / "calibration.trace"
    toc = run_dir / "calibration-toc.xml"
    status = run_dir / "calibration-status.json"
    if not hardware_udid or not isinstance(pid, int) or isinstance(pid, bool) or pid <= 0:
        raise CaptureError("invalid calibration device or PID")
    if any(path.exists() for path in (trace, toc, status)):
        raise CaptureError("refuse to reuse calibration outputs")
    commands = [
        ["xcrun", "xctrace", "record", "--device", hardware_udid,
         "--template", "Activity Monitor", "--attach", str(pid), "--time-limit", "15s",
         "--output", str(trace)],
        ["xcrun", "xctrace", "export", str(trace), "--toc", "--output", str(toc)],
    ]
    outcome = {"device": hardware_udid, "pid": pid, "commands": [], "capture_complete": False,
               "mapping_verified": False, "error": None}
    try:
        for argv in commands:
            result = runner(argv, capture_output=True, text=True, timeout=120, check=False)
            outcome["commands"].append({"argv": argv, "exit_code": result.returncode,
                                        "stdout": result.stdout, "stderr": result.stderr})
            if result.returncode != 0:
                raise CaptureError(f"calibration command exited {result.returncode}")
        if not trace.exists() or not toc.is_file() or toc.stat().st_size == 0:
            raise CaptureError("calibration trace or table of contents is missing")
        outcome.update(capture_complete=True, toc_sha256=hashlib.sha256(toc.read_bytes()).hexdigest())
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["capture_complete"]:
        raise CaptureError(outcome["error"])
    return outcome


def launch_app(run_dir, device, manifest, runner=subprocess.run):
    """Launch the installed app once; PID remains unverified until process inventory."""
    run_dir = Path(run_dir).resolve(strict=True)
    receipt = run_dir / "launch.json"
    status = run_dir / "launch-status.json"
    if receipt.exists() or status.exists():
        raise CaptureError("refuse to reuse a launch receipt")
    outcome = {"exit_code": None, "complete": False, "pid_verified": False, "error": None}
    try:
        with (run_dir / "install.json").open(encoding="utf-8") as stream:
            installed = json.load(stream)
        with (run_dir / "install-status.json").open(encoding="utf-8") as stream:
            install_status = json.load(stream)
        if not isinstance(installed, dict) or not isinstance(install_status, dict) or install_status.get("complete") is not True:
            raise CaptureError("install has no successful receipt")
        reader = device_reader()
        identifiers = list(reader.find_values(installed.get("result", {}), "launchServicesIdentifier"))
        if len(identifiers) != 1 or not isinstance(identifiers[0], str) or not identifiers[0]:
            raise CaptureError("installed app launch identifier is missing or ambiguous")
        environment = json.dumps({"YEBISU_HISTORY_QA": json.dumps(manifest, separators=(",", ":"))},
                                 separators=(",", ":"))
        argv = ["xcrun", "devicectl", "device", "process", "launch", "--device", device,
                "--environment-variables", environment, "--launch-persistent-identifier", identifiers[0],
                "--json-output", str(receipt), "com.shin1ohno.yebisu"]
        result = runner(argv, capture_output=True, text=True, timeout=120, check=False)
        outcome.update(argv=argv, exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        if result.returncode != 0 or not receipt.is_file():
            raise CaptureError(f"device launch failed or receipt is missing (exit {result.returncode})")
        with receipt.open(encoding="utf-8") as stream:
            document = json.load(stream)
        if not isinstance(document, dict) or document.get("error") is not None:
            raise CaptureError("device launch JSON contains an error")
        pids = list(reader.find_values(document.get("result", {}), "processIdentifier"))
        if len(pids) != 1 or not isinstance(pids[0], int) or isinstance(pids[0], bool) or pids[0] <= 0:
            raise CaptureError("launch PID is missing or ambiguous")
        outcome.update(complete=True, pid=pids[0])
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome


def collect_preflight(run_dir, device, run_id, pid, runner=subprocess.run):
    """Retain operational probes; real process and crash formats remain unverified."""
    run_dir = Path(run_dir).resolve(strict=True)
    if not device or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id):
        raise CaptureError("invalid device or run identifier")
    output_names = ("processes-before.json", "crashes-before.json", "history-start.jsonl")
    status = run_dir / "preflight-status.json"
    if status.exists() or any((run_dir / name).exists() for name in output_names):
        raise CaptureError("refuse to reuse preflight outputs")
    processes, crashes, history = [run_dir / name for name in output_names]
    copy_json = run_dir / "history-copy.json"
    if copy_json.exists():
        raise CaptureError("refuse to reuse copy receipt")
    commands = [
        ["xcrun", "devicectl", "device", "info", "processes", "--device", device,
         "--json-output", str(processes)],
        ["xcrun", "devicectl", "device", "info", "files", "--device", device,
         "--domain-type", "systemCrashLogs", "--json-output", str(crashes)],
        ["xcrun", "devicectl", "device", "copy", "from", "--device", device,
         "--domain-type", "appDataContainer", "--domain-identifier", "com.shin1ohno.yebisu",
         "--source", f"Documents/history-{run_id}.jsonl", "--destination", str(history),
         "--json-output", str(copy_json)],
    ]
    outcome = {"commands": [], "probes_complete": False, "process_format_verified": False,
               "crash_format_verified": False, "error": None}
    try:
        for argv, output in zip(commands, (processes, crashes, copy_json), strict=True):
            result = runner(argv, capture_output=True, text=True, timeout=60, check=False)
            outcome["commands"].append({"argv": argv, "exit_code": result.returncode,
                                        "stdout": result.stdout, "stderr": result.stderr})
            if result.returncode != 0 or not output.is_file():
                raise CaptureError(f"preflight probe failed or missing output (exit {result.returncode})")
            with output.open(encoding="utf-8") as stream:
                document = json.load(stream)
            if not isinstance(document, dict) or document.get("error") is not None:
                raise CaptureError("preflight probe JSON contains an error")
            info = document.get("info")
            if not isinstance(info, dict) or info.get("outcome") != "success":
                raise CaptureError("preflight probe JSON does not confirm success")
        if not history.is_file() or history.stat().st_size == 0:
            raise CaptureError("run-start receipt was not copied")
        records = parse_receipt_prefix(history, run_id, pid)
        with (run_dir / "build" / "build-signed.json").open(encoding="utf-8") as stream:
            signed = json.load(stream)
        check_start_identity(records[0], signed)
        outcome["launch_id"] = records[0]["launch_id"]
        outcome["probes_complete"] = True
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["probes_complete"]:
        raise CaptureError(outcome["error"])
    return outcome
