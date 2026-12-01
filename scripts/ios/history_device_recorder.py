"""Natural-exit, owned main-trace recorder lifecycle."""

import importlib.util
import json
import math
import os
import secrets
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
                     monotonic=time.monotonic, listener=None):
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
    if (not isinstance(listener, dict) or not listener_owned(listener) or listener["process"].poll() is not None
            or not isinstance(listener.get("registration"), dict) or listener.get("run_id") != allocation.get("run_id")
            or listener["registration"].get("run_id") != listener["run_id"]
            or listener["registration"].get("key") != listener.get("key")
            or listener["registration"].get("registered") is not True):
        raise CaptureError("listener must be registered before recorder launch")
    argv = ["xcrun", "xctrace", "record", "--device", udid, "--template", "Activity Monitor",
            "--attach", str(pid), "--time-limit", f"{limit}s", "--output", str(target),
            "--notify-tracing-started", listener["key"]]
    result = {"complete":False, "ready":False, "pid":None, "address":None, "argv":argv,
              "limit_seconds":limit, "trace":str(target), "monotonic_start":monotonic(), "error":None}
    atomic_json(status, result)
    process = None
    try:
        check = "import os,sys;sys.exit(1 if os.path.lexists(sys.argv[1]) else 0)"
        run_literal(allocation["device_exec_prefix"], ["python3", "-I", "-B", "-c", check, str(target)],
                    run / "main-recorder-new-path.json", runner=runner)
        result["monotonic_start"] = monotonic()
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
            result["local_created_ns"] = time.time_ns()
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
        try:
            stop_listener(listener)
            verify_listener_stopped(run, allocation, listener["registration"], runner, time.sleep)
        except (CaptureError, OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            result["error"] = f"{result['error']}; listener cleanup failed: {error}"
            atomic_json(status, result)
        raise CaptureError(result["error"])
    return result, process


def wait_main_trace(run_dir, allocation, started, process, returns_at_close, *, runner=subprocess.run,
                    monotonic=time.monotonic, sleep=time.sleep, inventory=None, expected_returns=20, completion_at_close=None):
    """Wait for natural exit; never signal or remove a live recorder."""
    run = Path(run_dir).resolve(strict=True)
    status = run / "main-recorder-end.json"
    if type(expected_returns) is not int or expected_returns not in (0, 20) or (expected_returns == 0 and not callable(completion_at_close)):
        raise CaptureError("matrix trace requires its own live completion proof")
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
    count, last_live_returns, last_live_complete = 0, 0, expected_returns == 20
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
                if last_live_returns != expected_returns or not last_live_complete:
                    result["state"] = "incomplete"
                    raise CaptureError("trace closed before 20 returns completed" if expected_returns == 20 else "trace closed before matrix fill completed")
                (inventory or inventory_binary_directory)(run, started["trace"], "main-trace", allocation["device_exec_prefix"])
                result.update(state="finished", complete=True)
                break
            if state != "live" or monotonic() >= deadline:
                raise CaptureError("recorder did not exit naturally within limit and 60-second grace")
            observed = returns_at_close()
            if type(observed) is not int or not last_live_returns <= observed <= expected_returns:
                raise CaptureError("return progress is invalid or moved backwards")
            last_live_returns = observed
            result["last_live_returns"] = observed
            if expected_returns == 0:
                complete = completion_at_close()
                if type(complete) is not bool: raise CaptureError("matrix completion proof is invalid")
                last_live_complete = last_live_complete or complete
                result["matrix_complete_while_live"] = last_live_complete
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


LISTENER_SUPERVISOR = r'''
import json,os,select,signal,stat,subprocess,sys,tempfile,time
from pathlib import Path
root=Path(sys.argv[1]);run_id,key,barrier=sys.argv[2:5]
registration=root/'listener-registration.json';notification=root/'listener-notification.json';status=root/'listener-supervisor-status.json'
child=None

def write_once(path,value):
    fd,name=tempfile.mkstemp(prefix='.listener-',dir=root)
    try:
        os.fchmod(fd,0o600)
        with os.fdopen(fd,'w',encoding='utf-8') as stream:
            json.dump(value,stream,sort_keys=True);stream.write('\n');stream.flush();os.fsync(stream.fileno())
        os.link(name,path)
    finally:
        if os.path.exists(name):os.unlink(name)

def stopped(_signum,_frame):
    raise RuntimeError('owned listener supervisor stopped')

try:
    metadata=root.lstat()
    if root.is_symlink() or not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid!=os.getuid() or metadata.st_mode&0o077:
        raise ValueError('listener directory is not owner-only')
    if any(os.path.lexists(path) for path in (registration,notification,status)):
        raise ValueError('listener receipts already exist')
    signal.signal(signal.SIGTERM,stopped)
    child=subprocess.Popen(['/usr/bin/notifyutil','-1',key,'-1',barrier],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,bufsize=1)
    time.sleep(.5)
    post=subprocess.run(['/usr/bin/notifyutil','-p',barrier],capture_output=True,text=True,timeout=5,check=False)
    if post.returncode!=0:raise ValueError('listener barrier post failed')
    if not select.select([child.stdout],[],[],5)[0] or child.stdout.readline()!=barrier+'\n':
        raise ValueError('listener barrier missing or mismatched')
    registered=time.time_ns()
    write_once(registration,{'run_id':run_id,'key':key,'barrier':barrier,'registered':True,
                             'registered_ns':registered,'supervisor_pid':os.getpid(),'listener_pid':child.pid})
    if not select.select([child.stdout],[],[],30)[0]:raise TimeoutError('start notification timed out')
    line=child.stdout.readline(); observed=time.time_ns()
    if line!=key+'\n':raise ValueError('start notification name mismatch')
    rest,errors=child.communicate(timeout=3)
    if child.returncode!=0 or rest or errors:raise ValueError('listener exit or output is invalid')
    write_once(notification,{'run_id':run_id,'key':key,'count':1,'notification_ns':observed,
                             'supervisor_pid':os.getpid(),'listener_pid':child.pid})
    write_once(status,{'run_id':run_id,'complete':True,'error':None})
except (OSError,ValueError,RuntimeError,subprocess.SubprocessError) as error:
    if root.is_dir() and not os.path.lexists(status):
        try:write_once(status,{'run_id':run_id,'complete':False,'error':str(error)})
        except OSError:pass
    sys.exit(1)
finally:
    if child is not None and child.poll() is None:
        child.terminate()
        try:child.wait(timeout=3)
        except subprocess.TimeoutExpired:
            child.kill();child.wait(timeout=3)
'''

LISTENER_READ = r"""
import json,os,stat,sys
from pathlib import Path
root=Path(sys.argv[1]); name=sys.argv[2]
if name not in ('listener-registration.json','listener-notification.json','listener-supervisor-status.json'):
    raise ValueError('invalid listener receipt')
meta=root.lstat()
if root.is_symlink() or not stat.S_ISDIR(meta.st_mode) or meta.st_uid!=os.getuid() or meta.st_mode&0o077:
    raise ValueError('listener directory is not owner-only')
path=root/name
try:
    fd=os.open(path,os.O_RDONLY | os.O_NOFOLLOW)
except FileNotFoundError:
    print('null');sys.exit(0)
with os.fdopen(fd,'r',encoding='utf-8') as stream:
    info=os.fstat(stream.fileno())
    if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode&0o077 or info.st_size>16384:
        raise ValueError('listener receipt is not an owner-only regular file')
    print(json.dumps(json.load(stream)))
"""


def listener_owned(listener):
    process = listener.get("process")
    return (process is not None and type(listener.get("pid")) is int and listener["pid"] > 0
            and process.pid == listener["pid"] and process.args == listener.get("argv"))


def stop_listener(listener):
    """Stop only the locally held listener supervisor, never the recorder."""
    if not listener_owned(listener):
        raise CaptureError("listener supervisor owner handle changed")
    process = listener["process"]
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)



LISTENER_ABSENCE = r"""
import json,os,sys
live=[]
for value in sys.argv[1:]:
    pid=int(value)
    if pid<=0: raise ValueError('invalid owned listener PID')
    try: os.kill(pid,0)
    except ProcessLookupError: continue
    except PermissionError: pass
    live.append(pid)
print(json.dumps(live))
"""


def verify_listener_stopped(run, allocation, registration, runner, sleep):
    """Observe both remote listener PIDs absent without signalling either PID."""
    pids = [registration.get("supervisor_pid"), registration.get("listener_pid")]
    if any(type(pid) is not int or pid <= 0 for pid in pids) or pids[0] == pids[1]:
        raise CaptureError("listener cleanup lacks two verified process IDs")
    for index in range(10):
        command = ["python3", "-I", "-B", "-c", LISTENER_ABSENCE, *(str(pid) for pid in pids)]
        output = run_literal(allocation["device_exec_prefix"], command,
                             run / f"listener-cleanup-probe-{index:02d}.json", runner=runner, timeout=10)
        live = json.loads(output)
        if live == []: return
        if not isinstance(live, list) or any(type(pid) is not int or pid not in pids for pid in live):
            raise CaptureError("listener cleanup probe returned invalid PIDs")
        sleep(0.1)
    raise CaptureError("owned listener processes were not observed to exit")


def read_listener_receipt(run, allocation, name, index, runner):
    command = ["python3", "-I", "-B", "-c", LISTENER_READ, allocation["device_run_dir"], name]
    output = run_literal(allocation["device_exec_prefix"], command,
                         run / f"listener-read-{index:04d}.json", runner=runner, timeout=10)
    return json.loads(output)


def start_listener(run_dir, allocation, *, runner=subprocess.run, popen=subprocess.Popen,
                   monotonic=time.monotonic, sleep=time.sleep):
    """Register both keys and observe the barrier before any recorder exists."""
    run = Path(run_dir).resolve(strict=True)
    run_id = allocation.get("run_id")
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or Path(allocation.get("device_run_dir", "")).name != run_id):
        raise CaptureError("listener run identity is invalid")
    token = secrets.token_hex(16)
    key = f"com.shin1ohno.yebisu.history.{run_id}.{token}.started"
    barrier = f"com.shin1ohno.yebisu.history.{run_id}.{token}.barrier"
    argv = _capture.literal_argv(allocation["device_exec_prefix"], ["python3", "-I", "-B", "-c",
                                  LISTENER_SUPERVISOR, allocation["device_run_dir"], run_id, key, barrier])
    process = popen(argv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    listener = {"process":process, "pid":process.pid, "argv":argv, "key":key, "barrier":barrier,
                "run_id":run_id, "index":0, "registration":None}
    try:
        deadline = monotonic() + 10
        while monotonic() < deadline:
            if not listener_owned(listener) or process.poll() is not None:
                raise CaptureError("listener supervisor exited before registration")
            record = read_listener_receipt(run, allocation, "listener-registration.json", listener["index"], runner)
            listener["index"] += 1
            if record is not None:
                if (not isinstance(record, dict) or record.get("run_id") != run_id or record.get("key") != key
                        or record.get("barrier") != barrier or record.get("registered") is not True
                        or type(record.get("registered_ns")) is not int or record["registered_ns"] <= 0
                        or type(record.get("supervisor_pid")) is not int or record["supervisor_pid"] <= 0
                        or type(record.get("listener_pid")) is not int or record["listener_pid"] <= 0):
                    raise CaptureError("listener registration receipt is invalid")
                listener["registration"] = record
                return listener
            sleep(0.1)
        raise CaptureError("listener registration barrier timed out")
    except BaseException:
        if listener_owned(listener): stop_listener(listener)
        raise


def wait_trace_ready(run_dir, allocation, started, process, listener, *, runner=subprocess.run,
                     monotonic=time.monotonic, sleep=time.sleep):
    """Accept one ordered notification from a live recorder; calibration remains pending."""
    run = Path(run_dir).resolve(strict=True)
    outcome = {"ready":False, "calibrated":False, "physical_ready":False, "error":None}
    deadline = started["monotonic_start"] + 30
    try:
        registration = listener.get("registration")
        if not listener_owned(listener) or not isinstance(registration, dict):
            raise CaptureError("listener supervisor owner or registration changed")
        while monotonic() < deadline:
            record = read_listener_receipt(run, allocation, "listener-notification.json", listener["index"], runner)
            listener["index"] += 1
            if record is not None:
                if monotonic() >= deadline or not listener_owned(listener):
                    raise CaptureError("notification arrived after deadline or listener owner changed")
                if (not isinstance(record, dict) or record.get("run_id") != listener["run_id"]
                        or record.get("key") != listener["key"] or record.get("count") != 1
                        or record.get("supervisor_pid") != registration["supervisor_pid"]
                        or record.get("listener_pid") != registration["listener_pid"]
                        or type(record.get("notification_ns")) is not int):
                    raise CaptureError("listener notification receipt is invalid")
                if started.get("address") is not None:
                    detail = json.loads(run_literal(allocation["device_status_prefix"], [started["address"]],
                                            run / "main-recorder-ready-status.json", runner=runner, timeout=10))
                    if (detail.get("address") != started["address"] or detail.get("pid") != started["pid"]
                            or detail.get("argv") != started["argv"] or detail.get("state") != "live"
                            or type(detail.get("created_ms")) is not int):
                        raise CaptureError("owned recorder is not live at notification")
                    created_ns = detail["created_ms"] * 1000000
                else:
                    if process is None or process.pid != started["pid"] or process.poll() is not None:
                        raise CaptureError("owned recorder is not live at notification")
                    created_ns = started["local_created_ns"]
                if not registration["registered_ns"] < created_ns < record["notification_ns"]:
                    raise CaptureError("listener and recorder timestamps are not strictly ordered")
                outcome.update(ready=True, notification=record, recorder_created_ns=created_ns)
                break
            if not listener_owned(listener) or listener["process"].poll() is not None:
                raise CaptureError("listener exited before its notification")
            sleep(0.1)
        if not outcome["ready"]:
            raise CaptureError("listener notification timed out")
    except (CaptureError, OSError, ValueError, KeyError, TypeError, RuntimeError, subprocess.SubprocessError) as error:
        outcome["error"] = str(error)
    finally:
        if listener_owned(listener):
            try:
                stop_listener(listener)
                if isinstance(listener.get("registration"), dict):
                    verify_listener_stopped(run, allocation, listener["registration"], runner, sleep)
            except (OSError, ValueError, KeyError, subprocess.SubprocessError, CaptureError) as error:
                outcome.update(ready=False, error=f"listener cleanup failed: {error}")
        else:
            outcome.update(ready=False, error="listener supervisor owner handle changed")
        atomic_json(run / "main-recorder-readiness.json", outcome)
    return outcome
