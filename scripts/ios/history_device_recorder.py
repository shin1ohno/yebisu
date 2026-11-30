"""Natural-exit, owned main-trace recorder lifecycle."""

import importlib.util
import json
import math
from pathlib import Path
import re
import subprocess
import time

_spec = importlib.util.spec_from_file_location("history_device_capture", Path(__file__).with_name("history_device_capture.py"))
_capture = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_capture)
CaptureError = _capture.CaptureError
run_literal = _capture.run_literal
atomic_json = _capture.atomic_json
inventory_binary_directory = _capture.inventory_binary_directory


def require_remote_prefix(prefix, machine):
    if (not isinstance(prefix, list) or any(not isinstance(arg, str) or not arg for arg in prefix)
            or prefix[:2] != ["hc", "run"] or not prefix or prefix[-1] != "--"
            or prefix.count("--") != 1 or prefix.count("--json") != 1 or prefix.count("--bg") != 1
            or prefix.count("--no-parent") != 1 or prefix.count("--no-notify") != 1
            or any(arg == "--parent" or arg.startswith("--parent=") or arg in ("--keep", "--rm") for arg in prefix)
            or prefix.count("--on") != 1 or prefix.index("--on") + 1 >= len(prefix) - 1
            or prefix[prefix.index("--on") + 1] != machine):
        raise CaptureError("remote recorder needs an owned, unparented, non-notifying run prefix")


def start_main_trace(run_dir, allocation, udid, pid, identity, calibration, *, runner=subprocess.run, popen=subprocess.Popen,
                     monotonic=time.monotonic):
    """Start one bounded trace; retain a live local handle or an owned hc address."""
    run, limit = Path(run_dir).resolve(strict=True), allocation.get("recorder_time_limit")
    status, remote = run / "main-recorder-start.json", bool(allocation.get("device_exec_prefix"))
    target = Path(allocation.get("device_run_dir", "")) / "main.trace"
    if (status.exists() or type(limit) is not int or not 1 <= limit <= 7200 or not target.is_absolute()
            or not isinstance(udid, str) or not udid or type(pid) is not int or pid <= 0
            or not isinstance(identity, dict) or identity.get("calibrated") is not True or identity.get("pid") != pid
            or identity.get("bundle_id") != "com.shin1ohno.yebisu" or identity.get("executable") != "yebisu"
            or identity.get("udid") != udid
            or not isinstance(calibration, dict) or calibration.get("mapping_verified") is not True
            or calibration.get("pid") != pid or calibration.get("device") != udid):
        raise CaptureError("recorder allocation or calibrated process evidence is invalid")
    if remote and (allocation.get("device_read_prefix") != ["hc", "read"]
                   or allocation.get("device_status_prefix") != ["hc", "get", "--json"]
                   or allocation.get("device_remove_prefix") != ["hc", "rm", "--json"]):
        raise CaptureError("recorder status and removal must not signal")
    if remote:
        require_remote_prefix(allocation.get("device_run_prefix"), allocation.get("device_machine"))
    argv = ["xcrun", "xctrace", "record", "--device", udid, "--template", "Activity Monitor",
            "--attach", str(pid), "--time-limit", f"{limit}s", "--output", str(target)]
    result = {"complete":False, "ready":False, "pid":None, "address":None, "argv":argv,
              "limit_seconds":limit, "trace":str(target), "monotonic_start":monotonic(), "error":None}
    atomic_json(status, result)
    process = None
    try:
        check = "import os,sys;sys.exit(1 if os.path.lexists(sys.argv[1]) else 0)"
        run_literal(allocation["device_exec_prefix"], ["python3", "-I", "-B", "-c", check, str(target)],
                    run / "main-recorder-new-path.json", runner=runner)
        if remote:
            output = run_literal(allocation["device_run_prefix"], argv, run / "main-recorder-launch.json", runner=runner)
            started = json.loads(output)
            address = started.get("address") if isinstance(started, dict) else None
            machine = allocation.get("device_machine")
            if not isinstance(machine, str) or not machine or not re.fullmatch(re.escape(machine) + r"/t[0-9a-z]+", str(address)):
                raise CaptureError("recorder address is missing or does not match the allocated machine")
            result["address"] = address
            detail = json.loads(run_literal(allocation["device_status_prefix"], [address],
                                            run / "main-recorder-initial-status.json", runner=runner))
            if (not isinstance(detail, dict) or detail.get("address") != address or detail.get("state") != "live"
                    or type(detail.get("pid")) is not int or detail["pid"] <= 0 or detail.get("argv") != argv):
                raise CaptureError("recorder did not start as the owned command")
            result["pid"] = detail["pid"]
        else:
            with (run / "main-recorder-output.log").open("xb") as output:
                process = popen(argv, stdout=output, stderr=subprocess.STDOUT)
            if type(process.pid) is not int or process.pid <= 0:
                raise CaptureError("local recorder PID is invalid")
            result["pid"] = process.pid
        result["complete"] = True
    except (CaptureError, OSError, ValueError, KeyError, TypeError, RuntimeError, subprocess.SubprocessError) as error:
        result["error"] = str(error)
    atomic_json(status, result)
    if not result["complete"]:
        raise CaptureError(result["error"])
    return result, process


def wait_main_trace(run_dir, allocation, started, process, returns_at_close, *, runner=subprocess.run,
                    monotonic=time.monotonic, sleep=time.sleep, inventory=None):
    """Wait for natural exit; never signal or remove a live recorder."""
    run = Path(run_dir).resolve(strict=True)
    status = run / "main-recorder-end.json"
    if status.exists() or not isinstance(started, dict) or started.get("complete") is not True:
        raise CaptureError("recorder end is reused or start is incomplete")
    try:
        if json.loads((run / "main-recorder-start.json").read_text(encoding="utf-8")) != started:
            raise CaptureError("recorder start receipt differs from the owned handle")
    except (OSError, ValueError) as error:
        raise CaptureError(f"recorder start receipt is unavailable: {error}") from error
    limit = allocation.get("recorder_time_limit")
    if (type(limit) is not int or not 1 <= limit <= 7200 or started.get("limit_seconds") != limit
            or isinstance(started.get("monotonic_start"), bool) or not isinstance(started.get("monotonic_start"), (int, float))
            or not math.isfinite(started["monotonic_start"])):
        raise CaptureError("recorder time limit is invalid")
    remote = started.get("address") is not None
    if remote and (allocation.get("device_read_prefix") != ["hc", "read"]
                   or allocation.get("device_status_prefix") != ["hc", "get", "--json"]
                   or allocation.get("device_remove_prefix") != ["hc", "rm", "--json"]):
        raise CaptureError("recorder status and removal must not signal")
    result = {"state":"waiting", "address":started.get("address"), "pid":started.get("pid"),
              "complete":False, "error":None}
    atomic_json(status, result)
    deadline = started["monotonic_start"] + limit + 60
    count, last_live_returns = 0, 0
    try:
        while True:
            if remote:
                address = started["address"]
                output = run_literal(allocation["device_status_prefix"], [address],
                                     run / f"main-recorder-poll-{count:06d}.json", runner=runner, timeout=10)
                detail = json.loads(output)
                if (not isinstance(detail, dict) or detail.get("address") != address or detail.get("pid") != started["pid"]
                        or detail.get("argv") != started["argv"] or "exit_code" not in detail or "signal" not in detail):
                    raise CaptureError("recorder status identity changed")
                state, code, signal = detail.get("state"), detail.get("exit_code"), detail.get("signal")
            else:
                if process is None or process.pid != started["pid"]:
                    raise CaptureError("local recorder handle is missing or changed")
                code = process.poll(); state = "live" if code is None else "finished"
                signal = -code if code is not None and code < 0 else None
            result.update(state=state, last_observed_state=state, exit_code=code, signal=signal)
            if state == "finished":
                if remote:
                    output = run_literal(allocation["device_read_prefix"], ["--lines", "10000", address],
                                         run / "main-recorder-output.json", runner=runner)
                    if "[hc] incomplete" in output:
                        raise CaptureError("recorder output history is incomplete")
                if monotonic() > deadline:
                    raise CaptureError("recorder exit was not observed within the deadline")
                if type(code) is not int or code != 0 or signal is not None:
                    raise CaptureError("recorder exited unsuccessfully or by signal")
                if remote:
                    run_literal(allocation["device_remove_prefix"], [address], run / "main-recorder-remove.json", runner=runner)
                if last_live_returns != 20:
                    result["state"] = "incomplete"
                    raise CaptureError("trace closed before 20 returns completed")
                (inventory or inventory_binary_directory)(run, started["trace"], "main-trace", allocation["device_exec_prefix"])
                result.update(state="finished", complete=True)
                break
            if state != "live" or monotonic() >= deadline:
                raise CaptureError("recorder did not exit naturally within limit and 60-second grace")
            observed = returns_at_close()
            if type(observed) is not int or not last_live_returns <= observed <= 20:
                raise CaptureError("return progress is invalid or moved backwards")
            last_live_returns = observed
            result["last_live_returns"] = observed
            atomic_json(status, result)
            count += 1
            sleep(min(5, max(0, deadline - monotonic())))
    except (CaptureError, OSError, ValueError, KeyError, TypeError, RuntimeError, subprocess.SubprocessError) as error:
        result["error"] = str(error)
        if result["state"] != "incomplete": result["state"] = "failed"
    atomic_json(status, result)
    if not result["complete"]:
        raise CaptureError(result["error"])
    return result
