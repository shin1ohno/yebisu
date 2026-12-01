"""Owned process execution and retained device evidence for history QA."""

import hashlib
import importlib.util
import json
import math
import codecs
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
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


def parse_completed_receipts(path, run_id, pid):
    """Freeze the primary window at its unique flushed end record."""
    records = parse_receipt_prefix(path, run_id, pid)
    endings = [index for index, record in enumerate(records) if record.get("kind") == "run-end"]
    if len(endings) != 1 or records[endings[0]].get("completed_returns") != 20:
        raise CaptureError("unique flushed run-end with 20 returns is missing")
    return records[:endings[0] + 1]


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
    names = [Path(arg).name.lower() for arg in prefix]
    if any(name in ("ssh", "ssh.exe") for name in names):
        raise CaptureError("ssh prefixes do not preserve literal argv")
    shells = {"sh", "bash", "zsh", "dash", "ksh", "fish"}
    if any(name in shells and any(flag in ("-c", "--command") for flag in prefix[index + 1:])
           for index, name in enumerate(names)):
        raise CaptureError("shell-command prefixes are not literal argv wrappers")
    return prefix + command


def run_literal(prefix, command, receipt_path, runner=subprocess.run, timeout=120):
    """Keep one wrapper invocation's output and return only on zero exit."""
    argv = literal_argv(prefix, command)
    if type(timeout) is not int or not 1 <= timeout <= 600:
        raise CaptureError("invalid wrapper timeout")
    receipt_path = Path(receipt_path)
    if receipt_path.exists():
        raise CaptureError("refuse to reuse wrapper receipt")
    outcome = {"argv": argv, "exit_code": None, "stdout": "", "stderr": "", "error": None}
    try:
        result = runner(argv, capture_output=True, text=True, timeout=timeout, check=False)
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


def pull_text(run_dir, source, destination, device_machine, device_exec_prefix, runner=subprocess.run):
    """Pull text in hc line pages and verify device-side length and digest."""
    run_dir = Path(run_dir).resolve(strict=True)
    destination = Path(destination).resolve(strict=False)
    source_path = Path(source)
    if (not source_path.is_absolute() or source_path.suffix.lower() not in (".json", ".jsonl", ".xml", ".log", ".txt")
            or not destination.is_relative_to(run_dir) or destination == run_dir or destination.exists()):
        raise CaptureError("text transfer paths are invalid or already used")
    if not isinstance(device_machine, str) or (device_machine and not device_exec_prefix):
        raise CaptureError("remote device machine needs an explicit device execution prefix")
    manifest_path = run_dir / "transfer-manifest.json"
    if manifest_path.exists():
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        if not isinstance(manifest, list):
            raise CaptureError("transfer manifest is invalid")
    else:
        manifest = []
    index = len(manifest) + 1
    outcome = {"source": str(source_path), "destination": str(destination), "device_machine": device_machine,
               "size": None, "sha256": None, "pages": 0, "complete": False, "error": None}
    temporary = None
    try:
        destination.parent.mkdir(parents=True, exist_ok=True)
        def command(label, args):
            return run_literal(device_exec_prefix, args, run_dir / f"transfer-{index}-{label}.json", runner=runner)
        size_text = command("size", ["wc", "-c", str(source_path)])
        line_text = command("lines", ["wc", "-l", str(source_path)])
        hash_text = command("sha256", ["shasum", "-a", "256", str(source_path)])
        size = int(size_text.split()[0])
        newline_count = int(line_text.split()[0])
        digest = hash_text.split()[0].lower()
        if size < 0 or newline_count < 0 or not re.fullmatch(r"[0-9a-f]{64}", digest):
            raise CaptureError("remote text metadata is invalid")
        fd, temporary = tempfile.mkstemp(prefix=f".transfer-{index}-", dir=destination.parent)
        hasher = hashlib.sha256()
        decoder = codecs.getincrementaldecoder("utf-8")("strict")
        written = 0
        newlines = 0
        with os.fdopen(fd, "wb") as out:
            def append(data):
                nonlocal written, newlines
                if b"\0" in data:
                    raise CaptureError("binary data refused by text transfer")
                decoder.decode(data, final=False)
                out.write(data)
                hasher.update(data)
                written += len(data)
                newlines += data.count(b"\n")
            if not device_machine:
                with source_path.open("rb") as source_stream:
                    while chunk := source_stream.read(1024 * 1024):
                        append(chunk)
                outcome["pages"] = 1
            else:
                offset, total_lines = 1, None
                while total_lines is None or offset <= total_lines:
                    argv = ["hc", "file", "read", "--json", "--on", device_machine,
                            "--offset", str(offset), "--limit", "10000", str(source_path)]
                    page = runner(argv, capture_output=True, text=True, timeout=120, check=False)
                    if page.returncode != 0:
                        atomic_json(run_dir / f"transfer-{index}-page-error.json",
                                    {"argv": argv, "exit_code": page.returncode,
                                     "stdout": page.stdout, "stderr": page.stderr})
                        raise CaptureError("device text page failed")
                    data = json.loads(page.stdout)
                    first, last, total = data.get("first"), data.get("last"), data.get("lines")
                    text = data.get("text")
                    if (type(first) is not int or type(last) is not int or type(total) is not int
                            or not isinstance(text, str) or first != offset or total < 0
                            or (total_lines is not None and total != total_lines)
                            or last > total or (total and last < first) or (not total and last != 0)):
                        raise CaptureError("device text page has inconsistent line bounds")
                    payload = text.encode("utf-8")
                    if len(payload) > 8 * 1024 * 1024 or (last < total and not payload.endswith(b"\n")):
                        raise CaptureError("device text page is oversized or partial")
                    append(payload)
                    outcome["pages"] += 1
                    total_lines = total
                    offset = last + 1
            decoder.decode(b"", final=True)
            out.flush()
            os.fsync(out.fileno())
        if written != size or newlines != newline_count or hasher.hexdigest() != digest:
            raise CaptureError("text transfer size, line count, or SHA-256 mismatch")
        os.replace(temporary, destination)
        temporary = None
        outcome.update(size=size, sha256=digest, complete=True)
    except (CaptureError, OSError, ValueError, IndexError, UnicodeError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
        if temporary is not None:
            outcome["partial"] = temporary
    manifest.append(outcome)
    atomic_json(manifest_path, manifest)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome


DIRECTORY_INVENTORY = r'''
import hashlib,json,os,pathlib,sys
root=pathlib.Path(sys.argv[1])
if not root.is_absolute() or root.is_symlink() or not root.is_dir():
    raise SystemExit("invalid artifact directory")
items=[]
for directory,dirs,files in os.walk(root,followlinks=False):
    base=pathlib.Path(directory)
    for name in dirs:
        if (base/name).is_symlink():
            raise SystemExit("artifact symlink refused")
    for name in files:
        path=base/name
        if path.is_symlink() or not path.is_file():
            raise SystemExit("artifact non-file refused")
        digest=hashlib.sha256()
        before=path.stat()
        count=0
        with path.open("rb") as stream:
            while chunk:=stream.read(1024*1024):
                digest.update(chunk)
                count+=len(chunk)
        after=path.stat()
        if (before.st_ino,before.st_size,before.st_mtime_ns)!=(after.st_ino,after.st_size,after.st_mtime_ns) or count!=after.st_size:
            raise SystemExit("artifact changed during inventory")
        items.append({"path":str(path.relative_to(root)),"size":count,"sha256":digest.hexdigest()})
items.sort(key=lambda item:item["path"])
if not items:
    raise SystemExit("artifact directory is empty")
print(json.dumps(items,sort_keys=True,separators=(",",":")))
'''


def inventory_binary_directory(run_dir, remote_path, label, device_exec_prefix, runner=subprocess.run):
    """Hash each device-side bundle file without transferring the binary bundle."""
    run_dir = Path(run_dir).resolve(strict=True)
    if label not in ("app", "calibration-trace", "main-trace") or not Path(remote_path).is_absolute():
        raise CaptureError("invalid device artifact inventory")
    output = run_literal(device_exec_prefix, ["python3", "-I", "-B", "-c", DIRECTORY_INVENTORY, remote_path],
                         run_dir / f"inventory-{label}-command.json", runner=runner)
    try:
        items = json.loads(output)
    except ValueError as error:
        raise CaptureError("device artifact inventory is not JSON") from error
    if (not isinstance(items, list) or not items or any(
            not isinstance(item, dict) or not isinstance(item.get("path"), str)
            or type(item.get("size")) is not int or item["size"] < 0
            or not isinstance(item.get("sha256"), str) or not re.fullmatch(r"[0-9a-f]{64}", item["sha256"])
            for item in items)):
        raise CaptureError("device artifact inventory has invalid entries")
    names = [item["path"] for item in items]
    if names != sorted(set(names)) or any(Path(name).is_absolute() or ".." in Path(name).parts for name in names):
        raise CaptureError("device artifact inventory is unordered or unsafe")
    result = {"device_path": remote_path, "files": items,
              "inventory_sha256": hashlib.sha256(output.encode()).hexdigest()}
    atomic_json(run_dir / f"inventory-{label}.json", result)
    return result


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
    argv = [sys.executable, str(source / "scripts/guarded.py"), "bash", str(source / "scripts/ios/bundle.sh"), "--package", "yebisu",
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
    atomic_json(status, outcome)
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
    atomic_json(status, outcome)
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
    atomic_json(status, outcome)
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


def snapshot_history(run_dir, device, run_id, pid, index, runner=subprocess.run):
    """Copy one new app receipt snapshot, rejecting gaps or rewritten history."""
    run = Path(run_dir).resolve(strict=True)
    if (not isinstance(device, str) or not device or not isinstance(run_id, str)
            or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or type(pid) is not int or pid <= 0 or type(index) is not int or not 1 <= index <= 999999):
        raise CaptureError("invalid history snapshot identity")
    history = run / f"history-snapshot-{index:06d}.jsonl"
    receipt = run / f"history-snapshot-{index:06d}-copy.json"
    status = run / f"history-snapshot-{index:06d}-status.json"
    if any(path.exists() for path in (history, receipt, status)):
        raise CaptureError("refuse to reuse snapshot output")
    previous = run / f"history-snapshot-{index - 1:06d}.jsonl" if index > 1 else run / "history-start.jsonl"
    if not previous.is_file():
        raise CaptureError("previous history snapshot is missing")
    parse_receipt_prefix(previous, run_id, pid)
    argv = ["xcrun", "devicectl", "device", "copy", "from", "--device", device,
            "--domain-type", "appDataContainer", "--domain-identifier", "com.shin1ohno.yebisu",
            "--source", f"Documents/history-{run_id}.jsonl", "--destination", str(history),
            "--json-output", str(receipt)]
    outcome = {"index":index, "argv":argv, "complete":False, "error":None}
    atomic_json(status, outcome)
    try:
        result = runner(argv, capture_output=True, text=True, timeout=60, check=False)
        outcome.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        if result.returncode != 0 or not history.is_file() or not receipt.is_file():
            raise CaptureError("history snapshot copy failed or omitted output")
        document = json.loads(receipt.read_text(encoding="utf-8"))
        if (not isinstance(document, dict) or document.get("error") is not None
                or not isinstance(document.get("info"), dict) or document["info"].get("outcome") != "success"):
            raise CaptureError("history snapshot copy JSON does not confirm success")
        records = parse_receipt_prefix(history, run_id, pid)
        if not history.read_bytes().startswith(previous.read_bytes()):
            raise CaptureError("history snapshot was truncated or rewritten")
        outcome.update(complete=True, last_sequence=records[-1]["sequence"], bytes=history.stat().st_size)
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome


def terminate_after_inspection(run_dir, device, runner=subprocess.run, exit_validator=None):
    """End only the verified owned primary PID, once, after complete inspection."""
    from datetime import datetime, timezone
    run = Path(run_dir).resolve(strict=True)
    status = run / "planned-end.json"
    listing = run / "processes-after-planned-end.json"
    if status.exists() or listing.exists():
        raise CaptureError("refuse to reuse planned termination evidence")
    if not isinstance(device, str) or not device or any(ord(char) < 32 for char in device):
        raise CaptureError("invalid selected device")
    try:
        launch = json.loads((run / "launch-status.json").read_text(encoding="utf-8"))
        identity = json.loads((run / "process-identity.json").read_text(encoding="utf-8"))
        inspection_name = "case-inspection.json" if (run / "case-status.json").is_file() else "primary-inspection.json"
        inspected = json.loads((run / inspection_name).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise CaptureError(f"post-inspection evidence is unavailable: {error}") from error
    pid = launch.get("pid") if isinstance(launch, dict) else None
    if (type(pid) is not int or pid <= 0 or launch.get("complete") is not True
            or not isinstance(identity, dict) or identity.get("pid") != pid
            or identity.get("calibrated") is not True or identity.get("device") != device
            or identity.get("bundle_id") != "com.shin1ohno.yebisu" or identity.get("executable") != "yebisu"
            or not isinstance(inspected, dict) or inspected.get("pid") != pid
            or inspected.get("device") != device or inspected.get("trace_complete") is not True
            or inspected.get("process_complete") is not True or inspected.get("crash_complete") is not True
            or type(inspected.get("end_sequence")) is not int or inspected["end_sequence"] <= 0):
        raise CaptureError("primary inspection or owned process identity is incomplete")
    if not callable(exit_validator):
        raise CaptureError("device process exit mapping is not calibrated")
    argv = ["xcrun", "devicectl", "device", "process", "terminate", "--device", device, "--pid", str(pid)]
    outcome = {"pid": pid, "device": device, "reason": "post-inspection case transition",
               "time": datetime.now(timezone.utc).isoformat(), "argv": argv, "exit_observed": False,
               "complete": False, "error": None}
    atomic_json(status, outcome)
    try:
        result = runner(argv, capture_output=True, text=True, timeout=60, check=False)
        outcome.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        if result.returncode != 0:
            raise CaptureError(f"owned process termination exited {result.returncode}")
        probe = ["xcrun", "devicectl", "device", "info", "processes", "--device", device,
                 "--json-output", str(listing)]
        result = runner(probe, capture_output=True, text=True, timeout=60, check=False)
        outcome["exit_probe"] = {"argv": probe, "exit_code": result.returncode,
                                 "stdout": result.stdout, "stderr": result.stderr}
        if result.returncode != 0 or not listing.is_file():
            raise CaptureError("post-termination process listing failed")
        observed = exit_validator(json.loads(listing.read_text(encoding="utf-8")), pid, identity)
        if not isinstance(observed, dict) or observed.get("calibrated") is not True or observed.get("absent") is not True:
            raise CaptureError("owned process exit was not verified")
        outcome.update(exit_observed=True, complete=True)
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    atomic_json(status, outcome)
    if not outcome["complete"]:
        raise CaptureError(outcome["error"])
    return outcome


def validate_synthetic_process_rows(rows, expected_pid, bundle_id, executable):
    return synthetic_bundle_adapter("validate_synthetic_process_rows", rows, expected_pid, bundle_id, executable)


def validate_synthetic_memory_rows(rows, expected_pid, metric, unit, start, end, max_gap):
    return synthetic_bundle_adapter("validate_synthetic_memory_rows", rows, expected_pid, metric, unit, start, end, max_gap)


def synthetic_bundle_adapter(name, *args):
    spec = importlib.util.spec_from_file_location("history_device_bundle", Path(__file__).with_name("history_device_bundle.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    try:
        return getattr(module, name)(*args)
    except module.EvidenceError as error:
        raise CaptureError(str(error)) from error


def validate_synthetic_report(report, expected_pid, executable):
    return synthetic_bundle_adapter("validate_synthetic_report", report, expected_pid, executable)


def validate_synthetic_inventory(entries):
    return synthetic_bundle_adapter("validate_synthetic_inventory", entries)


HOST_CONFIG_PROBE = r'''
import hashlib, json, os, re, sys, tomllib
from pathlib import Path
pid = int(sys.argv[1])
if pid <= 0:
    raise ValueError("invalid core PID")
proc = Path("/proc") / str(pid)
def process_start():
    stat = (proc / "stat").read_text()
    return stat[stat.rfind(")") + 2:].split()[19]
before = process_start()
environment = {}
for entry in (proc / "environ").read_bytes().split(b"\0"):
    name, separator, value = entry.partition(b"=")
    if separator and name in (b"HOME", b"XDG_CONFIG_HOME"):
        key = os.fsdecode(name)
        if key in environment:
            raise ValueError("duplicate config environment variable")
        environment[key] = os.fsdecode(value)
home = Path(environment.get("HOME") or "/")
config_root = Path(environment.get("XDG_CONFIG_HOME") or home / ".config")
if not config_root.is_absolute():
    config_root = (proc / "cwd").resolve(strict=True) / config_root
path = (config_root / "herdr-core" / "config.toml").resolve(strict=True)
raw = path.read_bytes()
if len(raw) > 1024 * 1024:
    raise ValueError("config too large")
value = tomllib.loads(raw.decode("utf-8")).get("history_mb")
lines = [line for line in raw.decode("utf-8").splitlines() if re.match(r"^\s*history_mb\s*=", line)]
if type(value) is not float or value != 50.0 or len(lines) != 1:
    raise ValueError("effective history_mb is not uniquely 50.0")
if process_start() != before:
    raise ValueError("core PID changed while reading config")
print(json.dumps({"pid":pid, "process_start_ticks":before, "config_path":str(path),
                  "config_sha256":hashlib.sha256(raw).hexdigest(), "history_mb":value,
                  "history_line":lines[0], "effective":True}))
'''


def collect_host_config(run_dir, host_exec_prefix, core_pid, runner=subprocess.run, *, phase=None):
    """Read only the allocated Linux core's effective config through its own environment."""
    run_dir = Path(run_dir).resolve(strict=True)
    if type(core_pid) is not int or core_pid <= 0:
        raise CaptureError("invalid allocated core PID")
    if phase not in (None, "before-attach", "after-returns"):
        raise CaptureError("invalid host config phase")
    suffix = f"-{phase}" if phase else ""
    receipt = run_dir / f"host-config{suffix}-command.json"
    result_path = run_dir / f"host-config{suffix}.json"
    prefix_receipt = run_dir / f"host-config{suffix}-prefix.json"
    if receipt.exists() or result_path.exists() or prefix_receipt.exists():
        raise CaptureError("refuse to reuse host config evidence")
    verify_literal_prefix(host_exec_prefix, prefix_receipt, runner=runner)
    try:
        result = run_literal(host_exec_prefix, ["python3", "-I", "-B", "-c", HOST_CONFIG_PROBE, str(core_pid)],
                             receipt, runner=runner)
        document = json.loads(result)
        if (not isinstance(document, dict) or document.get("pid") != core_pid
                or document.get("history_mb") != 50.0 or document.get("effective") is not True
                or not isinstance(document.get("config_path"), str) or not document["config_path"].startswith("/")
                or not isinstance(document.get("config_sha256"), str)
                or not re.fullmatch(r"[0-9a-f]{64}", document["config_sha256"])
                or not isinstance(document.get("history_line"), str)
                or not isinstance(document.get("process_start_ticks"), str) or not document["process_start_ticks"].isdigit()):
            raise CaptureError("host config probe returned invalid evidence")
        atomic_json(result_path, document)
        return document
    except (ValueError, OSError, KeyError, TypeError) as error:
        raise CaptureError(f"host config evidence failed: {error}") from error


def collect_process_sample(run_dir, device, pid, index, runner=subprocess.run):
    """Retain one process listing; its real field mapping remains uncalibrated."""
    path = Path(run_dir)
    if path.is_symlink(): raise CaptureError("device run directory is a symlink")
    run = path.resolve(strict=True)
    metadata = run.stat()
    if (metadata.st_uid != os.getuid() or metadata.st_mode & 0o077 or not isinstance(device, str)
            or not device or any(ord(char) < 32 for char in device) or type(pid) is not int or pid <= 0
            or type(index) is not int or not 1 <= index <= 999999):
        raise CaptureError("invalid owned process sample allocation")
    output = run / f"processes-monitor-{index:06d}.json"
    status = run / f"processes-monitor-{index:06d}-status.json"
    if os.path.lexists(output) or os.path.lexists(status):
        raise CaptureError("refuse to reuse process monitor evidence")
    argv = ["xcrun", "devicectl", "device", "info", "processes", "--device", device, "--json-output", str(output)]
    result = {"index":index, "device":device, "pid":pid, "argv":argv, "capture_complete":False,
              "calibrated":False, "running":None, "error":None, "wall_start_ns":time.time_ns(),
              "monotonic_start_ns":time.monotonic_ns()}
    atomic_json(status, result)
    try:
        command = runner(argv, capture_output=True, text=True, timeout=60, check=False)
        result.update(exit_code=command.returncode, stdout=command.stdout, stderr=command.stderr,
                      wall_end_ns=time.time_ns(), monotonic_end_ns=time.monotonic_ns())
        if command.returncode != 0 or output.is_symlink() or not output.is_file():
            raise CaptureError("process monitor command failed or omitted its output")
        document = json.loads(output.read_text(encoding="utf-8"))
        if (not isinstance(document, dict) or document.get("error") is not None
                or not isinstance(document.get("info"), dict) or document["info"].get("outcome") != "success"):
            raise CaptureError("process monitor JSON does not confirm success")
        result["capture_complete"] = True
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        result["error"] = str(error)
    atomic_json(status, result)
    if not result["capture_complete"]: raise CaptureError(result["error"])
    return result


def collect_crash_inventory(run_dir, device, phase, runner=subprocess.run):
    """Retain an additional crash inventory without assuming its report schema."""
    path = Path(run_dir)
    if path.is_symlink(): raise CaptureError("device run directory is a symlink")
    run = path.resolve(strict=True)
    metadata = run.stat()
    if (metadata.st_uid != os.getuid() or metadata.st_mode & 0o077 or phase not in ("after", "final")
            or not isinstance(device, str) or not device or any(ord(char) < 32 for char in device)):
        raise CaptureError("invalid crash inventory allocation")
    output, status = run / f"crash-inventory-{phase}.json", run / f"crash-inventory-{phase}-status.json"
    if os.path.lexists(output) or os.path.lexists(status):
        raise CaptureError("refuse to reuse crash inventory evidence")
    argv = ["xcrun", "devicectl", "device", "info", "files", "--device", device,
            "--domain-type", "systemCrashLogs", "--json-output", str(output)]
    result = {"phase":phase, "device":device, "argv":argv, "capture_complete":False, "calibrated":False,
              "reports_complete":False, "error":None, "wall_start_ns":time.time_ns(),
              "monotonic_start_ns":time.monotonic_ns()}
    atomic_json(status, result)
    try:
        command = runner(argv, capture_output=True, text=True, timeout=60, check=False)
        result.update(exit_code=command.returncode, stdout=command.stdout, stderr=command.stderr,
                      wall_end_ns=time.time_ns(), monotonic_end_ns=time.monotonic_ns())
        if command.returncode != 0 or output.is_symlink() or not output.is_file():
            raise CaptureError("crash inventory command failed or omitted its output")
        document = json.loads(output.read_text(encoding="utf-8"))
        if (not isinstance(document, dict) or document.get("error") is not None
                or not isinstance(document.get("info"), dict) or document["info"].get("outcome") != "success"):
            raise CaptureError("crash inventory JSON does not confirm success")
        result["capture_complete"] = True
    except (CaptureError, OSError, ValueError, subprocess.SubprocessError) as error:
        result["error"] = str(error)
    atomic_json(status, result)
    if not result["capture_complete"]: raise CaptureError(result["error"])
    return result
