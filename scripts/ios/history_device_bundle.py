"""Evidence joins for the history gate; missing evidence is never a pass."""

from pathlib import PurePosixPath
import re


class EvidenceError(Exception):
    """Raw observations do not establish the required experiment."""


def validate_host_namespace(allocation):
    """Require an explicitly allocated disposable socket and protected sessions."""
    if not isinstance(allocation, dict):
        raise EvidenceError("host allocation is missing")
    keys = ("host_run_dir", "host_runtime_dir", "host_state_dir", "host_socket", "core_session")
    if any(not isinstance(allocation.get(key), str) or not allocation[key] for key in keys):
        raise EvidenceError("host namespace allocation is incomplete")
    session = allocation["core_session"]
    protected = allocation.get("protected_sessions")
    expected = allocation.get("expected_host_core")
    if (not isinstance(expected, dict) or not isinstance(expected.get("core_id"), str)
            or not re.fullmatch(r"[0-9a-fA-F]{32}", expected["core_id"])
            or not isinstance(expected.get("holder_instance"), str)
            or not re.fullmatch(r"[0-9a-fA-F]{32}", expected["holder_instance"])
            or type(expected.get("pid")) is not int or expected["pid"] <= 0
            or type(expected.get("observed_at_ms")) is not int or expected["observed_at_ms"] <= 0):
        raise EvidenceError("expected allocated core identity is missing or malformed")
    if (not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", session) or not isinstance(protected, list)
            or any(not isinstance(item, str) or not item for item in protected)
            or not {"default", "space-1795935329595"}.issubset(protected) or session in protected):
        raise EvidenceError("host session is protected or the protected session list is incomplete")
    root, runtime, state, socket = (PurePosixPath(allocation[key]) for key in keys[:4])
    if (any(not path.is_absolute() or ".." in path.parts for path in (root, runtime, state, socket))
            or runtime == root or state == root or not runtime.is_relative_to(root) or not state.is_relative_to(root)
            or runtime == state or socket != runtime / "herdr-core" / f"{session}.sock"):
        raise EvidenceError("host namespace paths are unsafe or do not match the allocated socket")
    result = {key:allocation[key] for key in (*keys, "protected_sessions", "expected_host_core")}
    result["expected_host_core"] = {**expected, "core_id":expected["core_id"].lower(),
                                    "holder_instance":expected["holder_instance"].lower()}
    return result


HOST_CORE_PROBE = r'''
import json,os,re,socket,stat,subprocess,sys,time
from pathlib import Path
root,runtime,state,sock=map(Path,sys.argv[1:5]);session=sys.argv[5];expected=json.loads(sys.argv[6])
out={"connected":False,"holders":[],"status":None,"stop":None,"error":None}
def absent(path):
    client=socket.socket(socket.AF_UNIX)
    try:
        os.chdir(path.parent);client.settimeout(2);client.connect(path.name);return False
    except OSError:return True
    finally:client.close()
def checked(path):
    resolved=path.resolve(strict=True)
    if not resolved.is_relative_to(root.resolve(strict=True)):raise ValueError("namespace escapes owned root")
    cursor=root
    for part in path.relative_to(root).parts:
        cursor=cursor/part; meta=cursor.lstat()
        if stat.S_ISLNK(meta.st_mode) or not stat.S_ISDIR(meta.st_mode) or meta.st_uid!=os.getuid() or meta.st_mode&0o077:
            raise ValueError("namespace directory is not owner-only")
    return resolved
try:
    meta=root.lstat()
    if stat.S_ISLNK(meta.st_mode) or not stat.S_ISDIR(meta.st_mode) or meta.st_uid!=os.getuid() or meta.st_mode&0o077:raise ValueError("host run directory is not owner-only")
    checked(runtime);checked(state);checked(sock.parent)
    socket_meta=sock.lstat()
    if sock != runtime/"herdr-core"/(session+".sock") or sock.is_symlink() or not stat.S_ISSOCK(socket_meta.st_mode) or socket_meta.st_uid!=os.getuid():raise ValueError("socket path is invalid")
    out["holders"]=sorted(p.name for p in sock.parent.iterdir() if re.fullmatch(re.escape(session)+r"\.holder\.[0-9a-f]+\.sock",p.name) and stat.S_ISSOCK(p.lstat().st_mode))
    if absent(sock):raise ValueError("allocated core socket is not accepting connections")
    out["connected"]=True
    env={k:v for k,v in os.environ.items() if not k.startswith(("HC_","HERDR_"))}
    env.update(HC_SESSION=session,XDG_RUNTIME_DIR=str(runtime),XDG_STATE_HOME=str(state))
    status=subprocess.run(["hc","server","status","--json"],env=env,capture_output=True,text=True,timeout=60,check=False)
    out["status_exit"]=status.returncode;out["status_stderr"]=status.stderr
    if status.returncode!=0:raise ValueError("allocated status command failed")
    document=json.loads(status.stdout);out["status"]=document
    ident={"core_id":document["core"]["id"],"pid":document["pid"],"holder_instance":document["holder"]["instance"]}
    if (not isinstance(ident["core_id"],str) or not re.fullmatch(r"[0-9a-fA-F]{32}",ident["core_id"]) or
        not isinstance(ident["holder_instance"],str) or not re.fullmatch(r"[0-9a-fA-F]{32}",ident["holder_instance"]) or
        type(ident["pid"]) is not int or ident["pid"]<=0 or document["holder"].get("current") is not True):raise ValueError("status identity is malformed")
    ident["core_id"]=ident["core_id"].lower();ident["holder_instance"]=ident["holder_instance"].lower()
    changed=any(ident[k]!=expected[k] for k in ident) or ("uptime_ms" in expected and (type(document.get("uptime_ms")) is not int or document["uptime_ms"]<max(expected["uptime_ms"],expected["elapsed_ms"])))
    if changed:
        pid=ident["pid"]
        if type(pid) is not int or pid<=0:raise ValueError("replacement PID is invalid")
        stop=subprocess.run(["hc","server","stop","--json"],env=env,capture_output=True,text=True,timeout=60,check=False)
        end=time.monotonic()+30
        while time.monotonic()<end:
            try:os.kill(pid,0)
            except ProcessLookupError:break
            time.sleep(.05)
        try:os.kill(pid,0);pid_absent=False
        except ProcessLookupError:pid_absent=True
        file_absent=not sock.exists();connect_failed=absent(sock)
        out["stop"]={"exit_code":stop.returncode,"stdout":stop.stdout,"stderr":stop.stderr,"pid_absent":pid_absent,"socket_file_absent":file_absent,"socket_connect_failed":connect_failed}
        out["holders_after"]=sorted(p.name for p in sock.parent.iterdir() if re.fullmatch(re.escape(session)+r"\.holder\.[0-9a-f]+\.sock",p.name) and stat.S_ISSOCK(p.lstat().st_mode))
        if stop.returncode!=0 or not pid_absent or not file_absent or not connect_failed:raise ValueError("allocated core changed and replacement cleanup failed")
        raise ValueError("allocated core boot identity changed")
except (OSError,ValueError,KeyError,TypeError,subprocess.SubprocessError) as error:out["error"]=str(error)
print(json.dumps(out,sort_keys=True))
'''


def editor_qa_join(run_id, fixture, spawned, events, owner_confirmation):
    """Join one editor check without claiming an unavailable emulator-mode signal."""
    if (not isinstance(run_id, str) or not run_id or not isinstance(fixture, dict)
            or fixture.get("run_id") != run_id or fixture.get("phase") != "editor-stopped"
            or type(fixture.get("editor_pid")) is not int or fixture["editor_pid"] <= 0
            or not isinstance(fixture.get("editor"), str) or not PurePosixPath(fixture["editor"]).is_absolute()
            or PurePosixPath(fixture["editor"]).name != "vi"
            or fixture.get("editor_alt_entry") is not True
            or fixture.get("editor_alt_entry_hex") not in ("1b5b3f3130343968", "1b5b3f3130343768", "1b5b3f343768")):
        raise EvidenceError("owned editor or alternate-screen entry evidence missing")
    terminal = fixture.get("terminal")
    ids = spawned.get("terminal_ids") if isinstance(spawned, dict) else None
    tabs = spawned.get("tab_ids") if isinstance(spawned, dict) else None
    if (not isinstance(terminal, str) or not isinstance(ids, list) or terminal not in ids[:-1]
            or spawned.get("run_id") != run_id or not isinstance(tabs, list) or len(tabs) != 2 or tabs[0] == tabs[1]):
        raise EvidenceError("editor pane or run does not match the app fixture")
    launch_id = spawned.get("launch_id")
    if (not isinstance(launch_id, str) or not launch_id or not isinstance(events, list)
            or any(not isinstance(row, dict) or row.get("run_id") != run_id or row.get("launch_id") != launch_id for row in events)):
        raise EvidenceError("editor app event window is invalid")
    if any(type(row.get("sequence")) is not int for row in events) or any(
            first["sequence"] >= second["sequence"] for first, second in zip(events, events[1:])):
        raise EvidenceError("editor app event order is invalid")
    transitions = [row for row in events if row.get("kind") == "tab-transition"]
    if (len(transitions) != 2 or (transitions[0].get("from"), transitions[0].get("to")) != (tabs[0], tabs[1])
            or (transitions[1].get("from"), transitions[1].get("to")) != (tabs[1], tabs[0])):
        raise EvidenceError("editor check needs exactly one away/back pair")
    visible = [row for row in events if row.get("kind") == "post-gate-visible" and row.get("terminal_id") == terminal
               and row.get("tab_id") == tabs[0] and row.get("sequence", 0) > transitions[1]["sequence"]]
    if (len(visible) != 1 or visible[0].get("blank") is not False
            or type(visible[0].get("history_rows")) is not int or visible[0]["history_rows"] != 0
            or type(visible[0].get("offset")) is not int or visible[0]["offset"] != 0):
        raise EvidenceError("fresh nonblank editor pane with zero history is missing")
    connection = visible[0].get("connection_id")
    if type(connection) is not int or connection <= 0 or any(row.get("connection_id") != connection for row in transitions):
        raise EvidenceError("editor check mixes connections")
    confirmed = (isinstance(owner_confirmation, dict) and owner_confirmation.get("run_id") == run_id
                 and owner_confirmation.get("source") == "controller" and owner_confirmation.get("confirmed") is True)
    return {"observed_editor_entry":True, "observed_zero_history":True, "owner_confirmed":confirmed,
            "physical_result":"unverified", "emulator_alt_mode":
            "unverified: not observable at the pinned revision (backend/terminal.rs:22-25; core/screen.rs alternate_screen_active=false)"}


def observed_gate_progress(records):
    """Report only fully scanned app intervals; do not infer physical acceptance."""
    if not isinstance(records, list) or not records or any(not isinstance(row, dict) for row in records):
        raise EvidenceError("missing app receipt prefix")
    spawned = [row for row in records if row.get("kind") == "fixture-spawned"]
    if not spawned:
        return {"pane_counts":[], "returns":0, "fill_complete":False, "fixture_spawned":False}
    if len(spawned) != 1:
        raise EvidenceError("fixture spawn receipt is ambiguous")
    ids = spawned[0].get("terminal_ids")
    if (not isinstance(ids, list) or len(ids) != 5 or any(not isinstance(item, str) or not item for item in ids)
            or len(set(ids)) != 5):
        raise EvidenceError("invalid primary fixture identities")
    target = set(ids[:4])
    current = {}
    last = {}
    transitions = []
    tabs = spawned[0].get("tab_ids")
    connection = spawned[0].get("connection_id")
    if not isinstance(tabs, list) or len(tabs) != 2 or tabs[0] == tabs[1]:
        raise EvidenceError("invalid target and parking tabs")
    completed = -1
    seen_spawn = False
    for row in records:
        kind = row.get("kind")
        if kind == "fixture-spawned":
            seen_spawn = True
        if kind in ("pane-census", "interval-complete") and not seen_spawn:
            raise EvidenceError("gate observation precedes fixture spawn")
        if kind == "tab-transition" and completed < 20:
            expected_pair = [(tabs[0], tabs[1]), (tabs[1], tabs[0])]
            if (completed < 0 or current or len(transitions) >= 2
                    or (row.get("from"), row.get("to")) != expected_pair[len(transitions)]
                    or row.get("connection_id") != connection):
                raise EvidenceError("unexpected tab transition during gate")
            transitions.append(row)
        if kind == "pane-census":
            index, terminal = row.get("return_index"), row.get("terminal_id")
            expected = completed + 1
            rows = 50_000 if expected == 0 else 10_000
            if (type(index) is not int or index != expected or expected > 20
                    or (expected > 0 and len(transitions) != 2) or row.get("connection_id") != connection
                    or not isinstance(terminal, str) or terminal not in target
                    or terminal in current or row.get("history_rows") != rows or row.get("columns") != 200
                    or type(row.get("live_rows")) is not int or row["live_rows"] <= 0
                    or row.get("contiguous") is not True or type(row.get("duplicates")) is not int or row["duplicates"] != 0):
                raise EvidenceError("incomplete or inconsistent pane census")
            oldest = 60_000 - rows - row["live_rows"]
            if (oldest < 0 or row.get("oldest_seen") != f"{terminal}:{oldest:07d}"
                    or row.get("newest_seen") != f"{terminal}:0059999"):
                raise EvidenceError("pane census marker endpoints mismatch")
            current[terminal] = rows
        elif kind == "interval-complete":
            index = row.get("return_index")
            if type(index) is not int or index != completed + 1 or set(current) != target:
                raise EvidenceError("interval is missing one or more pane censuses")
            panes = row.get("panes")
            if (not isinstance(panes, list) or len(panes) != 4
                    or any(not isinstance(p, dict) or not isinstance(p.get("terminal_id"), str) for p in panes)
                    or {p["terminal_id"] for p in panes} != target):
                raise EvidenceError("interval is missing one or more attachment receipts")
            if row.get("connection_id") != connection:
                raise EvidenceError("interval connection changed")
            if not observed_wire_ok(row, sorted(target)):
                raise EvidenceError("interval transport evidence is incomplete")
            completed = index
            last = current
            current = {}
            transitions = []
    displayed = current if current else last
    return {"pane_counts":[{"terminal_id":item, "history_rows":displayed[item]} for item in ids[:4] if item in displayed],
            "returns":max(completed, 0), "fill_complete":completed >= 0, "fixture_spawned":True}


def attachment_join(manifest, spawned, ready_events, core_before, core_first, elapsed_ms):
    """Join the allocated core and all blank, distinct app attachments."""
    if not isinstance(manifest, dict) or not isinstance(spawned, dict):
        raise EvidenceError("missing run manifest or spawn receipt")
    run_id = manifest.get("run_id")
    if not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id):
        raise EvidenceError("invalid run identity")
    panes, columns = manifest.get("panes"), manifest.get("columns")
    case = manifest.get("case")
    primary = case == "primary" and panes == 4 and columns == 200
    matrix = case == "matrix" and panes in (1, 2, 4) and columns in (120, 200) and (panes, columns) != (4, 200)
    if type(panes) is not int or type(columns) is not int or not (primary or matrix):
        raise EvidenceError("invalid primary or matrix layout")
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


def synthetic_memory(memory, start, records):
    """Reduce fabricated samples against fixed windows, retaining no real-device claim."""
    import math
    if not isinstance(memory, dict) or not isinstance(start, dict):
        raise EvidenceError("memory evidence missing")
    metric, tool = memory.get("metric"), memory.get("tool")
    samples, windows, cadence = memory.get("samples"), memory.get("windows"), memory.get("maximum_gap")
    if (not isinstance(metric, str) or not metric or not isinstance(tool, str) or not tool
            or not isinstance(samples, list) or not isinstance(windows, list) or not 2 <= len(windows) <= 22
            or isinstance(cadence, bool) or not isinstance(cadence, (int, float)) or not math.isfinite(cadence) or cadence <= 0):
        raise EvidenceError("memory mapping or samples missing")
    previous = None
    for sample in samples:
        if (not isinstance(sample, dict) or sample.get("pid") != start.get("pid") or sample.get("metric") != metric
                or sample.get("unit") != "bytes" or type(sample.get("bytes")) is not int or sample["bytes"] <= 0
                or isinstance(sample.get("time"), bool) or not isinstance(sample.get("time"), (int, float))
                or not math.isfinite(sample["time"])):
            raise EvidenceError("memory PID, column, unit or sample invalid")
        current = sample["time"]
        if previous is not None and (current <= previous or current - previous > cadence):
            raise EvidenceError("memory clock gap or ordering")
        previous = current
    values = []
    previous_end = None
    for index, window in enumerate(windows):
        if (not isinstance(window, dict) or window.get("index") != index
                or isinstance(window.get("start"), bool) or not isinstance(window.get("start"), (int, float))
                or isinstance(window.get("end"), bool) or not isinstance(window.get("end"), (int, float))
                or not math.isfinite(window["start"]) or not math.isfinite(window["end"])
                or window["end"] - window["start"] != 3
                or (previous_end is not None and window["start"] <= previous_end)):
            raise EvidenceError("memory interval invalid")
        if index > 0:
            begin = [row for row in records if row.get("kind") == "interval-start" and row.get("return_index") == index - 1]
            finish = [row for row in records if row.get("kind") == "interval-complete" and row.get("return_index") == index - 1]
            if (len(begin) != 1 or len(finish) != 1 or begin[0].get("monotonic_time") != window["start"]
                    or not isinstance(finish[0].get("monotonic_time"), (int, float))
                    or finish[0]["monotonic_time"] < window["end"] or begin[0]["sequence"] >= finish[0]["sequence"]):
                raise EvidenceError("memory interval does not match app receipts")
        selected = [row["bytes"] for row in samples if window["start"] <= row["time"] <= window["end"]]
        if not selected:
            raise EvidenceError("memory interval empty")
        values.append(max(selected))
        previous_end = window["end"]
    if not samples or samples[0]["time"] > windows[0]["start"] or samples[-1]["time"] < windows[-1]["end"]:
        raise EvidenceError("memory trace coverage incomplete")
    spawns = [row for row in records if row.get("kind") == "fixture-spawned"]
    if len(spawns) != 1 or spawns[0]["monotonic_time"] < windows[0]["end"]:
        raise EvidenceError("baseline was not complete before attachment")
    sizes = (start.get("cell_bytes"), start.get("row_bytes"))
    if any(type(value) is not int or value <= 0 for value in sizes):
        raise EvidenceError("runtime size receipt missing")
    return ({"metric": metric, "tool": tool, "arm64_cell_bytes": sizes[0], "arm64_row_bytes": sizes[1],
             "baseline_bytes": values[0], "peak_bytes": max(row["bytes"] for row in samples)}, values[1], values[2:])


def observed_wire_ok(event, target_ids, columns=200):
    """Check framed-byte reconciliation and the pane/channel receipt join."""
    wire, panes = event.get("wire"), event.get("panes")
    if not isinstance(wire, dict) or wire.get("incomplete") is not False or not isinstance(panes, list):
        return False
    attempts = wire.get("attempts")
    if not isinstance(attempts, list) or not all(isinstance(row, dict) for row in attempts):
        return False
    totals = [wire.get(key) for key in ("inbound_wire", "outbound_wire", "other_wire")]
    if any(type(value) is not int or value < 0 for value in totals):
        return False
    requests = [row.get("request_id") for row in attempts]
    if (any(type(value) is not int or value <= 0 for value in requests)
            or len(set(requests)) != len(requests)):
        return False
    for row in attempts:
        if any(type(row.get(key)) is not int or row[key] < 0
               for key in ("history", "columns", "rows", "inbound_payload", "inbound_wire", "outbound_wire")):
            return False
        if (row["inbound_payload"] > row["inbound_wire"] or type(row.get("closed")) is not bool
                or type(row.get("refused")) is not bool
                or (not row["refused"] and (type(row.get("channel")) is not int or row["channel"] <= 0))):
            return False
        if row.get("terminal_id") in target_ids and (row["history"] != 10_000 or row["columns"] != columns or row["refused"]):
            return False
    if sum(row["inbound_wire"] + row["outbound_wire"] for row in attempts) + totals[2] != totals[0] + totals[1]:
        return False
    if len(panes) != len(target_ids) or not all(isinstance(row, dict) for row in panes):
        return False
    if sorted(row.get("terminal_id") for row in panes if isinstance(row.get("terminal_id"), str)) != target_ids:
        return False
    for pane in panes:
        if (type(pane.get("request_id")) is not int or pane["request_id"] <= 0
                or type(pane.get("payload_bytes")) is not int or pane["payload_bytes"] < 0):
            return False
        matches = [row for row in attempts if row["request_id"] == pane.get("request_id")]
        if (len(matches) != 1 or matches[0].get("terminal_id") != pane.get("terminal_id")
                or matches[0]["closed"] or matches[0]["inbound_payload"] != pane.get("payload_bytes")):
            return False
    return True


def wire_continuous(events):
    previous = {}
    previous_totals = None
    for event in events:
        wire = event.get("wire")
        if not isinstance(wire, dict) or not isinstance(wire.get("attempts"), list):
            return False
        totals = tuple(wire.get(key) for key in ("inbound_wire", "outbound_wire", "other_wire"))
        if any(type(value) is not int or value < 0 for value in totals):
            return False
        if previous_totals is not None and any(now < before for now, before in zip(totals, previous_totals, strict=True)):
            return False
        previous_totals = totals
        current = {row["request_id"]: row for row in wire["attempts"] if isinstance(row, dict) and type(row.get("request_id")) is int}
        if len(current) != len(wire["attempts"]) or not set(previous).issubset(current):
            return False
        for request, before in previous.items():
            after = current[request]
            if (before.get("terminal_id") != after.get("terminal_id") or before.get("channel") != after.get("channel")
                    or any(type(after.get(key)) is not int or after[key] < before[key]
                           for key in ("inbound_payload", "inbound_wire", "outbound_wire"))):
                return False
        previous = current
    return True


def synthetic_crash(evidence, start, records):
    """Reduce fabricated process/inventory/report observations, never a real device result."""
    import math
    if not isinstance(evidence, dict) or evidence.get("inventory_complete") is not True or evidence.get("reports_complete") is not True:
        raise EvidenceError("process or crash collection incomplete")
    before, after, processes, reports = (evidence.get(key) for key in ("before", "after", "processes", "reports"))
    if not all(isinstance(value, list) for value in (before, after, processes, reports)):
        raise EvidenceError("process or crash inventory missing")
    if (not all(isinstance(value, str) and value for value in before + after)
            or len(before) != len(set(before)) or len(after) != len(set(after))):
        raise EvidenceError("crash inventory invalid")
    expected_pid, executable, bundle_id = start.get("pid"), evidence.get("executable"), start["identity"].get("bundle_id")
    if not isinstance(executable, str) or not executable:
        raise EvidenceError("executable identity missing")
    end = [row for row in records if row.get("kind") == "run-end"]
    if len(end) != 1:
        raise EvidenceError("run-end missing")
    before_time, after_time = evidence.get("before_time"), evidence.get("after_time")
    if (any(isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value)
            for value in (before_time, after_time)) or before_time > 0 or after_time < end[0]["monotonic_time"]):
        raise EvidenceError("crash inventory window incomplete")
    planned = evidence.get("planned_end")
    if planned is not None:
        if (not isinstance(planned, dict) or planned.get("pid") != expected_pid
                or planned.get("reason") != "post-inspection case transition"
                or planned.get("exit_observed") is not True
                or isinstance(planned.get("time"), bool) or not isinstance(planned.get("time"), (int, float))
                or not math.isfinite(planned["time"]) or planned["time"] < after_time):
            raise EvidenceError("planned end receipt is invalid or precedes inspection")
    previous = None
    terminated = False
    for row in processes:
        if (not isinstance(row, dict) or row.get("pid") != expected_pid or row.get("executable") != executable
                or row.get("bundle_id") != bundle_id or type(row.get("running")) is not bool
                or isinstance(row.get("time"), bool) or not isinstance(row.get("time"), (int, float))
                or not math.isfinite(row["time"])):
            raise EvidenceError("process continuity observation invalid")
        if previous is not None and (row["time"] <= previous or row["time"] - previous > 10):
            raise EvidenceError("process monitoring gap")
        previous = row["time"]
        terminated |= not row["running"] and (planned is None or row["time"] < planned["time"])
    if not processes or processes[0]["time"] > 0 or previous < end[0]["monotonic_time"]:
        raise EvidenceError("process monitoring window incomplete")
    new_ids = set(after) - set(before)
    if any(not isinstance(row, dict) or not isinstance(row.get("id"), str) for row in reports):
        raise EvidenceError("unknown crash report")
    report_ids = [row["id"] for row in reports]
    if len(report_ids) != len(set(report_ids)) or set(report_ids) != new_ids:
        raise EvidenceError("new crash reports are incomplete or duplicated")
    jetsam, crash_count = False, 0
    for row in reports:
        when = row.get("time")
        if isinstance(when, bool) or not isinstance(when, (int, float)) or not math.isfinite(when):
            raise EvidenceError("crash report time missing")
        in_window = 0 <= when <= end[0]["monotonic_time"]
        if row.get("kind") == "crash":
            if type(row.get("pid")) is not int or not isinstance(row.get("executable"), str):
                raise EvidenceError("unknown crash report identity")
            crash_count += int(in_window and row["pid"] == expected_pid and row["executable"] == executable)
        elif row.get("kind") == "jetsam":
            involved = row.get("involved")
            if not isinstance(involved, list) or not all(isinstance(item, dict) and type(item.get("pid")) is int
                                                         and isinstance(item.get("executable"), str) for item in involved):
                raise EvidenceError("unknown jetsam report identity")
            jetsam |= in_window and any(item["pid"] == expected_pid and item["executable"] == executable for item in involved)
        else:
            raise EvidenceError("unknown crash report format")
    return {"terminated": terminated, "jetsam": jetsam, "crash_reports": crash_count}


def synthetic_candidate(transcript):
    """Build a schema-2 test candidate from synthetic producer receipts.

    This exercises the real validator without treating fake device data as a
    physical measurement. Real assembly remains blocked on calibrated adapters.
    """
    if not isinstance(transcript, dict) or transcript.get("source") != "synthetic":
        raise EvidenceError("physical evidence adapters are not calibrated")
    records = transcript.get("records")
    fixtures = transcript.get("fixtures")
    if not isinstance(records, list) or not isinstance(fixtures, list):
        raise EvidenceError("missing producer receipts")
    if not records or any(not isinstance(row, dict) for row in records):
        raise EvidenceError("invalid app receipt list")
    start = records[0]
    run_id, pid, launch = start.get("run_id"), start.get("pid"), start.get("launch_id")
    if (start.get("kind") != "run-start" or start.get("history_attached") is not False
            or not isinstance(run_id, str) or not run_id or type(pid) is not int or pid <= 0
            or not isinstance(launch, str) or not launch):
        raise EvidenceError("invalid disconnected run-start")
    import math
    previous_time = None
    for sequence, row in enumerate(records, 1):
        timestamp = row.get("monotonic_time")
        if (isinstance(timestamp, bool) or not isinstance(timestamp, (int, float)) or not math.isfinite(timestamp)
                or (previous_time is not None and timestamp < previous_time)):
            raise EvidenceError("invalid app receipt clock")
        previous_time = timestamp
        if (type(row.get("sequence")) is not int or row.get("sequence") != sequence or row.get("run_id") != run_id
                or row.get("pid") != pid or row.get("launch_id") != launch
                or row.get("kind") in ("observation-dropped", "observation-limit")):
            raise EvidenceError("incomplete or mixed app receipt sequence")
    spawned = [row for row in records if row.get("kind") == "fixture-spawned"]
    if len(spawned) != 1:
        raise EvidenceError("fixture spawn receipt missing or duplicated")
    spawned = spawned[0]
    ids, tabs = spawned.get("terminal_ids"), spawned.get("tab_ids")
    if (not isinstance(ids, list) or len(ids) != 5
            or not all(isinstance(value, str) and value for value in ids) or len(set(ids)) != 5
            or not isinstance(tabs, list) or len(tabs) != 2 or tabs[0] == tabs[1]):
        raise EvidenceError("fixture identities are invalid")
    target_ids = sorted(ids[:4])
    by_id = {}
    for row in fixtures:
        if not isinstance(row, dict) or row.get("terminal") not in target_ids or row.get("terminal") in by_id:
            raise EvidenceError("fixture completion identity mismatch")
        if (row.get("run_id") != run_id or row.get("phase") != "idle" or row.get("error") is not None
                or row.get("emitted") != 60_000 or row.get("first") != 0 or row.get("last") != 59_999
                or row.get("columns") != 200 or type(row.get("live_rows")) is not int or not 0 < row["live_rows"] <= 10_000):
            raise EvidenceError("fixture completion is incomplete")
        by_id[row["terminal"]] = row
    if set(by_id) != set(target_ids):
        raise EvidenceError("fixture completion is missing")
    device, memory, crash = transcript.get("device"), transcript.get("memory"), transcript.get("crash_observations")
    try:
        memory_fields, fill_memory, return_memory = synthetic_memory(memory, start, records)
    except EvidenceError:
        memory_fields, fill_memory, return_memory = None, None, None
    identity = start.get("identity")
    signed = transcript.get("signed")
    if (not isinstance(device, dict) or not isinstance(identity, dict) or not isinstance(signed, dict)
            or any(identity.get(field) != signed.get(field) or not isinstance(identity.get(field), str) or not identity[field]
                   for field in ("bundle_id", "app_sha", "fork_revision"))
            or identity.get("target") != "aarch64-apple-ios" or start.get("architecture") != "aarch64"
            or start.get("pointer_bits") != 64):
        raise EvidenceError("identity evidence missing or inconsistent")
    host = transcript.get("host")
    if (not isinstance(host, dict) or host.get("history_mb") != 50.0
            or not isinstance(host.get("name"), str) or not host["name"]
            or not isinstance(host.get("config_path"), str) or not host["config_path"].startswith("/")
            or not isinstance(host.get("config_sha256"), str) or not re.fullmatch(r"[0-9a-f]{64}", host["config_sha256"])
            or host.get("effective") is not True or type(host.get("pid")) is not int or host["pid"] <= 0
            or not isinstance(host.get("process_start_ticks"), str) or not host["process_start_ticks"].isdigit()
            or not isinstance(host.get("history_line"), str) or not host["history_line"]
            or spawned.get("host") != host["name"] or start.get("host") != host["name"]):
        raise EvidenceError("allocated host or history budget mismatch")
    cores = transcript.get("core_samples")
    phases = ("preflight", "before-attach", "after-fill", "after-returns")
    if not isinstance(cores, list) or len(cores) != len(phases):
        raise EvidenceError("core boot observations missing")
    previous, previous_time = None, None
    for phase, receipt in zip(phases, cores, strict=True):
        if (not isinstance(receipt, dict) or receipt.get("phase") != phase or receipt.get("complete") is not True
                or type(receipt.get("monotonic_start_ms")) is not int or type(receipt.get("monotonic_end_ms")) is not int
                or receipt["monotonic_start_ms"] < 0 or receipt["monotonic_end_ms"] < receipt["monotonic_start_ms"]):
            raise EvidenceError("core status receipt invalid")
        core = receipt.get("identity")
        if (not isinstance(core, dict) or core.get("core_id") != spawned.get("core_id")
                or type(core.get("pid")) is not int or core["pid"] <= 0
                or not isinstance(core.get("holder_instance"), str) or not core["holder_instance"]
                or type(core.get("uptime_ms")) is not int or core["uptime_ms"] < 0
                or type(core.get("started_ms")) is not int or core["started_ms"] < 0
                or (phase != "preflight" and receipt.get("hello_verified") is not True)):
            raise EvidenceError("core boot observation invalid")
        midpoint = (receipt["monotonic_start_ms"] + receipt["monotonic_end_ms"]) // 2
        if previous and (any(core[key] != previous[key] for key in ("core_id", "pid", "holder_instance"))
                         or midpoint < previous_time or core["uptime_ms"] < midpoint - previous_time
                         or core["uptime_ms"] < previous["uptime_ms"]
                         or abs(core["started_ms"] - previous["started_ms"]) > 1000):
            raise EvidenceError("core boot changed")
        previous, previous_time = core, midpoint
    if host["pid"] != cores[0]["identity"]["pid"]:
        raise EvidenceError("host config PID differs from allocated core")
    after_config = transcript.get("host_config_after")
    if (not isinstance(after_config, dict) or any(after_config.get(key) != host.get(key)
            for key in ("pid", "process_start_ticks", "config_path", "config_sha256", "history_mb", "effective"))):
        raise EvidenceError("host config changed during run")
    candidate = {
        "schema": 2,
        "device": {key: device[key] for key in ("kind", "name", "model", "os") if key in device},
        "app": {"bundle_id": identity.get("bundle_id"), "git_sha": identity.get("app_sha")},
        "fork": {"revision": identity.get("fork_revision")},
        "host": host,
        "scenario": {"panes": 4, "columns": 200, "filled_rows": 50_000},
    }
    intervals = [row for row in records if row.get("kind") == "interval-complete"]
    censuses = [row for row in records if row.get("kind") == "pane-census"]
    transitions = [row for row in records if row.get("kind") == "tab-transition"]
    initial = [row for row in records if row.get("kind") == "initial-replay"]
    ready = [row for row in records if row.get("kind") == "attachment-ready"]
    fill = [row for row in censuses if row.get("return_index") == 0]
    interval_ids = [row.get("return_index") for row in intervals]
    intervals_by_index = ({row["return_index"]: row for row in intervals}
                          if all(type(index) is int for index in interval_ids)
                          and len(set(interval_ids)) == len(interval_ids) else {})
    fill_rows = []
    for row in fill:
        terminal = row.get("terminal_id")
        fixture = by_id.get(terminal)
        if fixture is None:
            continue
        rows = row.get("history_rows")
        live = fixture["live_rows"]
        if type(rows) is not int or rows < 0 or rows + live > fixture["emitted"]:
            continue
        fill_rows.append({"terminal": terminal, "columns": row.get("columns"), "history_rows": rows,
                          "oldest_expected": f"{terminal}:{fixture['emitted'] - 50_000 - live:07d}",
                          "oldest_seen": row.get("oldest_seen"),
                          "newest_expected": f"{terminal}:{fixture['last']:07d}",
                          "newest_seen": row.get("newest_seen"), "contiguous": row.get("contiguous"),
                          "duplicates": row.get("duplicates")})
    if 0 in intervals_by_index:
        first_transition = min((row["sequence"] for row in transitions), default=10**18)
        fill_interval = intervals_by_index[0]
        stable = (len(initial) == 1 and len(ready) == 4 and observed_wire_ok(initial[0], target_ids)
                  and observed_wire_ok(fill_interval, target_ids)
                  and initial[0].get("connection_id") == spawned.get("connection_id")
                  and fill_interval.get("connection_id") == spawned.get("connection_id")
                  and initial[0]["sequence"] < fill_interval["sequence"]
                  and sorted(row.get("terminal_id") for row in ready if isinstance(row.get("terminal_id"), str)) == target_ids
                  and all(row.get("connection_id") == spawned.get("connection_id") and row.get("epoch") == initial[0].get("epoch")
                          and row.get("blank") is True and row.get("history_rows") == 0 and row.get("offset") == 0
                          and row.get("columns") == 200 and row.get("live_rows") == by_id[row["terminal_id"]]["live_rows"]
                          and row["sequence"] < fill_interval["sequence"] for row in ready))
        if stable:
            before = {item["terminal_id"]: item for item in initial[0]["panes"]}
            after = {item["terminal_id"]: item for item in fill_interval["panes"]}
            stable = (wire_continuous([initial[0], fill_interval])
                      and all(before[id]["request_id"] == after[id]["request_id"]
                              and after[id]["payload_bytes"] > before[id]["payload_bytes"] for id in target_ids))
        candidate["fill"] = {"connection_kept": bool(stable and all(row.get("connection_id") == spawned.get("connection_id")
                                                     and initial[0]["sequence"] < row["sequence"] < fill_interval["sequence"]
                                                     and row["sequence"] < first_transition for row in fill)),
                             "panes": fill_rows}
        if fill_memory is not None:
            candidate["fill"]["memory_bytes"] = fill_memory
    if memory_fields is not None:
        candidate["memory"] = memory_fields
    returns = []
    final_rows = []
    for index in range(1, 21):
        interval = intervals_by_index.get(index)
        group = [row for row in censuses if row.get("return_index") == index]
        if interval is None:
            break
        group_ids = [row.get("terminal_id") for row in group]
        sizes = [row.get("history_rows") for row in group]
        pair = transitions[2 * index - 2:2 * index]
        ordered = (len(pair) == 2 and pair[0].get("from") == tabs[0] and pair[0].get("to") == tabs[1]
                   and pair[1].get("from") == tabs[1] and pair[1].get("to") == tabs[0]
                   and pair[0]["sequence"] < pair[1]["sequence"] < interval["sequence"]
                   and all(pair[1]["sequence"] < row["sequence"] < interval["sequence"] for row in group)
                   and all(row.get("connection_id") == spawned.get("connection_id") for row in pair + group + [interval]))
        previous = intervals_by_index.get(index - 1)
        ordered = ordered and previous is not None and previous["sequence"] < pair[0]["sequence"]
        valid = (ordered and observed_wire_ok(interval, target_ids)
                 and len(group) == 4 and all(isinstance(value, str) for value in group_ids)
                 and sorted(group_ids) == target_ids and all(type(value) is int for value in sizes)
                 and len(set(sizes)) == 1)
        expected_oldest, seen_oldest, expected_newest, seen_newest = [], [], [], []
        duplicates = 0
        for row in sorted(group, key=lambda item: str(item.get("terminal_id"))):
            terminal = row.get("terminal_id")
            fixture = by_id.get(terminal)
            history = row.get("history_rows")
            if fixture is None or type(history) is not int or history < 0 or history + fixture["live_rows"] > 60_000:
                valid = False
                continue
            old = f"{terminal}:{60_000 - 10_000 - fixture['live_rows']:07d}"
            new = f"{terminal}:0059999"
            expected_oldest.append(old); seen_oldest.append(row.get("oldest_seen"))
            expected_newest.append(new); seen_newest.append(row.get("newest_seen"))
            dup = row.get("duplicates")
            valid = (valid and row.get("columns") == fixture["columns"] and row.get("live_rows") == fixture["live_rows"]
                     and row.get("oldest_seen") == old and row.get("newest_seen") == new
                     and row.get("contiguous") is True and dup == 0)
            if type(dup) is int:
                duplicates += dup
            else:
                valid = False
        panes = interval.get("panes")
        if not isinstance(panes, list) or len(panes) != 4 or sorted(item.get("terminal_id") for item in panes if isinstance(item, dict)) != target_ids:
            valid = False
            panes = []
        payloads = [item.get("payload_bytes") for item in panes]
        if len(payloads) != 4 or any(type(value) is not int or value <= 0 for value in payloads):
            valid = False
        sample = {"index": index, "markers_ok": bool(valid)}
        if sizes and all(type(value) is int for value in sizes) and len(set(sizes)) == 1:
            sample["history_rows"] = sizes[0]
        if len(payloads) == 4 and all(type(value) is int for value in payloads):
            sample["transfer_bytes"] = sum(payloads)
        if return_memory is not None and len(return_memory) >= index:
            sample["memory_bytes"] = return_memory[index - 1]
        returns.append(sample)
        final_rows = [expected_oldest, seen_oldest, expected_newest, seen_newest, valid, duplicates]
    candidate["returns"] = returns
    if len(returns) == 20 and final_rows:
        old, old_seen, new, new_seen, valid, duplicates = final_rows
        candidate["markers"] = {"oldest_expected": json_text(old), "oldest_seen": json_text(old_seen),
                                "newest_expected": json_text(new), "newest_seen": json_text(new_seen),
                                "contiguous": bool(valid), "duplicates": duplicates}
    if len(initial) == 1 and isinstance(initial[0].get("panes"), list):
        initial_panes = initial[0]["panes"]
        initial_payloads = [row.get("payload_bytes") for row in initial_panes if isinstance(row, dict)]
        measured = initial_panes + [item for interval in intervals if interval.get("return_index") in range(1, len(returns) + 1)
                                    for item in interval.get("panes", []) if isinstance(item, dict)]
        requests = [row.get("request_id") for row in measured if isinstance(row, dict)]
        initial_ids = [row.get("terminal_id") for row in initial_panes if isinstance(row, dict)]
        if (observed_wire_ok(initial[0], target_ids)
                and 0 in intervals_by_index and observed_wire_ok(intervals_by_index[0], target_ids)
                and wire_continuous([initial[0], intervals_by_index[0]] + [intervals_by_index[index] for index in range(1, len(returns) + 1)])
                and all(observed_wire_ok(interval, target_ids) for interval in intervals if interval.get("return_index") in range(1, len(returns) + 1))
                and len(initial_ids) == 4 and all(isinstance(value, str) for value in initial_ids)
                and sorted(initial_ids) == target_ids and initial[0].get("connection_id") == spawned.get("connection_id")
                and len(initial_payloads) == 4 and all(type(value) is int and value >= 0 for value in initial_payloads)
                and len(requests) == 4 + 4 * len(returns)
                and all(type(request) is int and request > 0 for request in requests)
                and len(set(requests)) == len(requests)
                and all(type(row.get("transfer_bytes")) is int for row in returns)):
            candidate["transfer"] = {"attaches": len(requests),
                                     "total_bytes": sum(initial_payloads) + sum(row["transfer_bytes"] for row in returns)}
    endings = [row for row in records if row.get("kind") == "run-end"]
    ended = (len(endings) == 1 and endings[0].get("completed_returns") == 20 and len(transitions) == 40
             and len(returns) == 20 and endings[0]["sequence"] > intervals_by_index[20]["sequence"])
    if ended:
        try:
            candidate["crash"] = synthetic_crash(crash, start, records)
        except EvidenceError:
            pass
    return candidate


def json_text(value):
    import json
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def produce_candidate(run_dir, transcript, app_sha, fork_sha, runner=None):
    """Persist one test candidate and invoke the unchanged CLI; never publish a physical pass."""
    import json
    import os
    from pathlib import Path
    import subprocess
    import sys
    import tempfile
    run_dir = Path(run_dir).resolve(strict=True)
    status_path = run_dir / "validator-status.json"
    source = transcript.get("source") if isinstance(transcript, dict) else None
    candidate_path = run_dir / ("bundle.synthetic.json" if source == "synthetic" else "bundle.partial.json")
    if status_path.exists() or candidate_path.exists():
        raise EvidenceError("refuse to reuse candidate outputs")
    failure = None
    try:
        candidate = synthetic_candidate(transcript)
    except (EvidenceError, KeyError, TypeError, ValueError) as error:
        candidate = {"schema": 2}
        failure = str(error)
    fd, temporary = tempfile.mkstemp(prefix=".candidate-", dir=run_dir)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(candidate, stream, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, candidate_path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)
    check = Path(__file__).with_name("history-check.py")
    argv = [sys.executable, "-I", "-B", str(check), str(candidate_path), "--app-sha", app_sha, "--fork-sha", fork_sha]
    execute = runner or subprocess.run
    try:
        result = execute(argv, capture_output=True, text=True, timeout=30, check=False)
        status = {"source": source, "candidate": str(candidate_path), "validator_exit": result.returncode,
                  "stdout": result.stdout, "stderr": result.stderr, "failure": failure,
                  "physical_accepted": False}
    except (OSError, subprocess.SubprocessError) as error:
        status = {"source": source, "candidate": str(candidate_path), "validator_exit": None,
                  "stdout": "", "stderr": str(error), "failure": failure or "validator unavailable",
                  "physical_accepted": False}
    fd, temporary = tempfile.mkstemp(prefix=".validator-", dir=run_dir)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(status, stream, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, status_path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)
    return status


def validate_synthetic_report(report, expected_pid, executable):
    """Reject unknown normalized report shapes; real IPS mapping is uncalibrated."""
    if not isinstance(report, dict) or report.get("kind") not in ("crash", "jetsam"):
        raise EvidenceError("unknown report format")
    if type(report.get("pid")) is not int or report["pid"] != expected_pid:
        raise EvidenceError("report PID mismatch")
    if report.get("executable") != executable or not isinstance(report.get("timestamp"), str) or not report["timestamp"]:
        raise EvidenceError("report identity or time missing")
    return {"calibrated": False, "kind": report["kind"]}


def validate_synthetic_inventory(entries):
    """Validate normalized synthetic inventory rows; the device mapping is uncalibrated."""
    if not isinstance(entries, list):
        raise EvidenceError("invalid crash inventory")
    seen = set()
    for row in entries:
        if not isinstance(row, dict):
            raise EvidenceError("invalid crash inventory entry")
        name, size = row.get("name"), row.get("size")
        if (not isinstance(name, str) or not name or name in seen or "/" in name
                or name in (".", "..") or type(size) is not int or size < 0):
            raise EvidenceError("invalid or duplicate crash inventory entry")
        seen.add(name)
    return {"calibrated": False, "names": sorted(seen)}

def validate_synthetic_process_rows(rows, expected_pid, bundle_id, executable):
    """Validate normalized synthetic rows; the real devicectl mapping is uncalibrated."""
    if type(expected_pid) is not int or expected_pid <= 0:
        raise EvidenceError("invalid expected PID")
    if not isinstance(rows, list) or not all(isinstance(row, dict) for row in rows):
        raise EvidenceError("invalid synthetic process rows")
    matches = [row for row in rows if row.get("pid") == expected_pid]
    if len(matches) != 1 or type(matches[0].get("pid")) is not int:
        raise EvidenceError("target PID is missing or ambiguous")
    if matches[0].get("bundle_id") != bundle_id or matches[0].get("executable") != executable:
        raise EvidenceError("process identity mismatch")
    return {"calibrated": False, "pid": expected_pid}



def validate_synthetic_memory_rows(rows, expected_pid, metric, unit, start, end, max_gap):
    """Check normalized synthetic samples without asserting an xctrace schema."""
    import math
    if unit != "bytes":
        raise EvidenceError("memory unit mismatch")
    if not isinstance(metric, str) or not metric:
        raise EvidenceError("missing memory column")
    if type(expected_pid) is not int or expected_pid <= 0 or not isinstance(rows, list):
        raise EvidenceError("invalid memory sample input")
    if (any(isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value)
            for value in (start, end, max_gap)) or end <= start or max_gap <= 0):
        raise EvidenceError("invalid memory interval")
    selected = []
    first, previous = None, None
    for row in rows:
        if not isinstance(row, dict) or row.get("pid") != expected_pid:
            raise EvidenceError("memory PID mismatch")
        if row.get("metric") != metric or row.get("unit") != unit:
            raise EvidenceError("memory column or unit mismatch")
        timestamp, value = row.get("time"), row.get("bytes")
        if (isinstance(timestamp, bool) or not isinstance(timestamp, (int, float))
                or not math.isfinite(timestamp) or type(value) is not int or value <= 0):
            raise EvidenceError("invalid memory sample")
        if previous is not None and (timestamp <= previous or timestamp - previous > max_gap):
            raise EvidenceError("memory clock gap or ordering")
        if first is None:
            first = timestamp
        previous = timestamp
        if start <= timestamp <= end:
            selected.append(value)
    if not selected:
        raise EvidenceError("empty memory interval")
    if first > start or previous < end:
        raise EvidenceError("memory interval coverage missing")
    return {"calibrated": False, "maximum": max(selected)}
