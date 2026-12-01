"""Status and device QA evidence presentation."""

import json
from datetime import datetime, timezone


OWNER_ACTIONS = [
    "Connect to the allocated disposable target once after the helper signals readiness.",
    "Perform 20 parking-to-target returns: 20 away and 20 back selections, waiting after each return.",
    "For the other five cases, tap the allocated host in the Hosts list once per case after trace and baseline readiness: five additional taps.",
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
    "xctrace start notification": "main-recorder-readiness.json",
}


def calibration_status(run):
    """Only name retained samples here; no file alone calibrates a parser."""
    result = []
    for label, name in CALIBRATION_SAMPLES.items():
        path = run / name
        state = "file present, parser uncalibrated" if path.is_file() and path.stat().st_size > 0 else "missing"
        if label == "xctrace start notification" and state != "missing":
            try:
                receipt = json.loads(path.read_text(encoding="utf-8"))
                if not isinstance(receipt, dict) or receipt.get("ready") is not True or not isinstance(receipt.get("notification"), dict):
                    state = "missing"
            except (OSError, ValueError):
                state = "missing"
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
                               "filling", "returning", "collecting", "physical-qa", "matrix"}
    data["stale"] = bool(active and age > 120)
    if data["stale"]:
        data["stale_detail"] = "latest active-run receipt is stale; inspect the retained evidence"
    postgate = run / "postgate-status.json"
    if postgate.is_file():
        with postgate.open(encoding="utf-8") as stream: progress = json.load(stream)
        if not isinstance(progress, dict) or progress.get("run_id") != run.name:
            data.update(phase="incomplete", failure="invalid post-gate status", owner_action="inspect retained evidence")
        elif progress.get("state") == "incomplete":
            data.update(phase="incomplete", failure=progress.get("reason") or "post-gate run incomplete", owner_action="inspect retained evidence")
        elif progress.get("state") == "running" and datetime.now(timezone.utc).timestamp() - postgate.stat().st_mtime > 120:
            data.update(stale=True, stale_detail="post-gate status is stale; inspect the retained evidence")
        elif progress.get("state") not in ("running", "review"):
            data.update(phase="incomplete", failure="invalid post-gate status state", owner_action="inspect retained evidence")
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
    for kind in ("scroll", "editor", "input"):
        confirmation = run / f"qa-{kind}-result.json"
        if confirmation.is_file():
            with confirmation.open(encoding="utf-8") as stream: outcome = json.load(stream)
            if not isinstance(outcome, dict) or outcome.get("state") in ("failed", "incomplete"):
                data.update(phase="incomplete", failure=outcome.get("error") if isinstance(outcome, dict) else "invalid QA confirmation",
                            owner_action="wait for the controller to inspect the physical QA response")
    for action in ("japanese", "hardware", "editor-start", "editor-stop"):
        control = run / f"qa-control-{action}-status.json"
        if control.is_file():
            with control.open(encoding="utf-8") as stream: outcome = json.load(stream)
            if not isinstance(outcome, dict) or outcome.get("error"):
                data.update(phase="incomplete", failure=outcome.get("error") if isinstance(outcome, dict) else "invalid QA control",
                            owner_action="wait for the controller to inspect fixture control")
            elif outcome.get("complete") is not True and datetime.now(timezone.utc).timestamp() - control.stat().st_mtime > 120:
                data.update(stale=True, stale_detail="QA fixture control is stale; inspect owned fixture")
    gate_status = run / "primary-gate-status.json"
    if gate_status.is_file():
        with gate_status.open(encoding="utf-8") as stream: data["primary_gate"] = json.load(stream)
        if data["primary_gate"].get("failure"):
            data.update(phase="incomplete", failure=data["primary_gate"]["failure"],
                        owner_action="wait for the controller to inspect gate evidence")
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




# The later M5 task must replace these adapters only after retaining real samples.
PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED = False


def record_primary_gate(run_dir, run_id, pid, candidate_path, snapshot_path, signed, inspection,
                        capture, atomic_json, runner=None):
    """Run the unchanged validator and keep a fail-closed primary gate receipt."""
    import re
    import subprocess
    import sys
    from pathlib import Path
    run = Path(run_dir).resolve(strict=True)
    status_path, pass_path = run / "primary-gate-status.json", run / "gate-pass.json"
    if status_path.exists() or pass_path.exists():
        raise ValueError("primary gate receipt is already present")
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id) or run.name != run_id
            or type(pid) is not int or pid <= 0 or not isinstance(signed, dict)):
        raise ValueError("primary gate identity is invalid")
    candidate, snapshot = Path(candidate_path), Path(snapshot_path)
    evidence_source = inspection.get("source") if isinstance(inspection, dict) else None
    result = {"run_id":run_id, "pid":pid, "candidate":str(candidate), "evidence_source":evidence_source,
              "validator_exit":None, "crash_complete":False, "accepted":False,
              "last_sequence":None, "failure":None, "source":"unverified"}
    atomic_json(status_path, result)
    try:
        if any(path.is_symlink() or not path.is_file() or not path.resolve().is_relative_to(run) for path in (candidate, snapshot)):
            raise ValueError("primary gate evidence is outside the owned run")
        records = capture.parse_completed_receipts(snapshot, run_id, pid)
        capture.check_start_identity(records[0], signed)
        result["last_sequence"] = records[-1]["sequence"]
        result["launch_id"] = records[0]["launch_id"]
        app_sha, fork_sha = signed.get("app_sha"), signed.get("fork_revision")
        if any(not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{40}", value) for value in (app_sha, fork_sha)):
            raise ValueError("signed build revisions are invalid")
        binding = None
        if evidence_source == "physical" and PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED:
            binding = (_qa_read_owned(candidate), _qa_read_owned(run / "validator-status.json"))
        check = Path(__file__).with_name("history-check.py")
        argv = [sys.executable, "-I", "-B", str(check), str(candidate), "--app-sha", app_sha, "--fork-sha", fork_sha]
        command = (runner or subprocess.run)(argv, capture_output=True, text=True, timeout=30, check=False)
        result.update(validator_exit=command.returncode, validator_stdout=command.stdout,
                      validator_stderr=command.stderr, validator_argv=argv)
        if command.returncode != 0: raise ValueError("unchanged history validator rejected the candidate")
        if (not isinstance(inspection, dict) or inspection.get("run_id") != run_id or inspection.get("pid") != pid
                or inspection.get("end_sequence") != result["last_sequence"] or inspection.get("source") != "physical"
                or any(inspection.get(key) is not True for key in ("trace_complete", "process_complete", "crash_complete", "raw_joins_complete"))):
            raise ValueError("physical inspection evidence is incomplete")
        if not PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED:
            raise ValueError("real M5 process, trace and crash evidence adapters are uncalibrated")
        import hashlib
        if binding is None or _qa_read_owned(candidate) != binding[0] or _qa_read_owned(run / "validator-status.json") != binding[1]:
            raise ValueError("physical producer evidence changed during validation")
        producer = _qa_json(binding[1][0])
        if (not isinstance(producer, dict) or producer.get("source") != "physical" or producer.get("failure") is not None
                or type(producer.get("validator_exit")) is not int or producer["validator_exit"] != 0 or producer.get("candidate") != str(candidate)
                or candidate.name != "bundle.physical.json" or producer.get("app_sha") != app_sha or producer.get("fork_sha") != fork_sha
                or producer.get("candidate_sha256") != hashlib.sha256(binding[0][0]).hexdigest()):
            raise ValueError("physical candidate lacks verified producer provenance")
        result["candidate_sha256"] = hashlib.sha256(binding[0][0]).hexdigest()
        result["producer_sha256"] = hashlib.sha256(binding[1][0]).hexdigest()
        result.update(source="physical", crash_complete=True, accepted=True)
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        result["failure"] = str(error)
    atomic_json(status_path, result)
    if result["accepted"]:
        atomic_json(pass_path, result)
    return result


def assemble_device_qa(run_id, source, candidate, gate, cases, reconnect, scroll, editor, inputs):
    """Render the existing checklist, keeping synthetic and incomplete evidence pending."""
    import re
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or source not in ("synthetic", "physical") or not isinstance(candidate, dict)
            or not isinstance(gate, dict) or gate.get("run_id") != run_id or not isinstance(cases, list)):
        raise ValueError("device QA inputs are invalid or belong to another run")
    def section(name):
        value = candidate.get(name)
        return value if isinstance(value, dict) else {}
    def text(value):
        if value is None or isinstance(value, (dict, list, bool)):
            return "pending"
        value = str(value).replace("|", "\\|").replace("\n", " ").replace("\r", " ").strip()
        return value if value else "pending"
    device, app, fork, host, memory = (section(name) for name in ("device", "app", "fork", "host", "memory"))
    baseline, peak = memory.get("baseline_bytes"), memory.get("peak_bytes")
    increase = peak - baseline if type(baseline) is int and type(peak) is int and 0 < baseline <= peak else None
    accepted = (source == "physical" and PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED
                and gate.get("source") == "physical" and gate.get("accepted") is True
                and type(gate.get("validator_exit")) is int and gate["validator_exit"] == 0
                and gate.get("crash_complete") is True)
    disposition = "PASS" if accepted else "pending"
    label = "Synthetic fixture; no physical result." if source == "synthetic" else "Physical evidence is unverified until all adapters and gate checks pass."
    lines = ["# Device QA record", "", f"Run: {text(run_id)}", "", label, "", "| Item | Result |", "| --- | --- |",
             f"| Device, OS | {text(device.get('name'))} / {text(device.get('os'))} |",
             f"| App build git SHA | {text(app.get('git_sha'))} |", f"| Fork revision | {text(fork.get('revision'))} |",
             f"| Herdr 2 host and history_mb | {text(host.get('name'))} / {text(host.get('history_mb'))} |",
             f"| Memory metric and tool | {text(memory.get('metric'))} / {text(memory.get('tool'))} |",
             f"| arm64 Cell / Row bytes | {text(memory.get('arm64_cell_bytes'))} / {text(memory.get('arm64_row_bytes'))} |",
             f"| Baseline, peak, increase (bytes) | {text(baseline)} / {text(peak)} / {text(increase)} |",
             f"| Bundle accepted by history-check.py | {disposition} |", ""]
    expected = {(1,120),(2,120),(4,120),(1,200),(2,200)}
    layouts, case_ids = set(), set()
    for case in cases:
        if (not isinstance(case, dict) or case.get("physical_result") != "pass" or case.get("memory_result") != "pass"
                or not isinstance(case.get("run_id"), str) or not case["run_id"] or case["run_id"] in case_ids): continue
        case_ids.add(case["run_id"])
        panes = case.get("panes")
        if not isinstance(panes, list) or not panes or any(not isinstance(pane, dict) for pane in panes): continue
        widths = {pane.get("columns") for pane in panes}
        if len(widths) == 1: layouts.add((len(panes), next(iter(widths))))
    def passed(value): return accepted and value is True
    def result(item): return item.get("run_id") == run_id and item.get("physical_result") == "pass" if isinstance(item, dict) else False
    physical_inputs = inputs.get("physical_results", {}) if isinstance(inputs, dict) and inputs.get("run_id") == run_id else {}
    if not isinstance(physical_inputs, dict): physical_inputs = {}
    checks = [
        ("One, two and four panes at 120 and 200 columns", passed(len(cases) == 5 and len(case_ids) == 5 and layouts == expected)),
        ("Four panes filled to 50,000 rows while attached", accepted),
        ("20 tab returns: markers, memory and transfer", accepted),
        ("SSH reconnect: duplicate-free replayed tail", passed(result(reconnect))),
        ("Touch scrolling and Jump to bottom", passed(result(scroll))),
        ("Live editor alternate screen after a return", passed(result(editor))),
        ("Japanese input and hardware keyboard", passed(physical_inputs.get("japanese") == "pass" and physical_inputs.get("hardware_keyboard") == "pass")),
        ("Cursor and IME candidate bounds", passed(physical_inputs.get("candidate_cursor") == "pass")),
    ]
    lines.extend(f"- [{'x' if done else ' '}] {label}" for label, done in checks)
    return "\n".join(lines) + "\n"


def write_device_qa(run_dir, report):
    """Write one immutable report inside the owned run."""
    import os
    import tempfile
    from pathlib import Path
    run = Path(run_dir).resolve(strict=True)
    path = run / "device-qa.md"
    if not isinstance(report, str) or not report or path.exists() or path.is_symlink():
        raise ValueError("device QA report is empty or already exists")
    fd, temporary = tempfile.mkstemp(prefix=".device-qa-", dir=run)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            stream.write(report); stream.flush(); os.fsync(stream.fileno())
        os.link(temporary, path)
    finally:
        if os.path.exists(temporary): os.unlink(temporary)
    return path


def assemble_matrix_results(allocation, observations, source, gate, coordinator, validate_allocation, wire_ok):
    """Join only the five allocated cases, leaving missing and synthetic results pending."""
    if source not in ("physical", "synthetic") or not isinstance(observations, list) or not isinstance(gate, dict):
        raise ValueError("matrix evidence source is invalid")
    expected = coordinator.matrix_cases(allocation, validate_allocation)
    primary_run = allocation.get("run_id")
    if gate.get("run_id") != primary_run:
        raise ValueError("matrix gate belongs to another run")
    if source == "physical" and (not PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED or gate.get("accepted") is not True):
        if observations: raise ValueError("matrix evidence cannot precede a verified primary gate")
    by_run = {}
    for observation in observations:
        if (not isinstance(observation, dict) or not isinstance(observation.get("run_id"), str)
                or observation["run_id"] in by_run):
            raise ValueError("matrix case identity is missing or repeated")
        by_run[observation["run_id"]] = observation
    expected_runs = {case["manifest"]["run_id"] for case in expected}
    if set(by_run) - expected_runs:
        raise ValueError("matrix case is outside the primary allocation")
    results = []
    for case in expected:
        manifest = case["manifest"]
        observation = by_run.get(manifest["run_id"])
        if observation is None:
            results.append({"run_id":manifest["run_id"], "case_id":manifest["case_id"], "panes":[],
                            "memory_result":"pending", "physical_result":"pending"})
            continue
        if observation.get("manifest") != manifest:
            raise ValueError("matrix case manifest differs from allocation")
        joined = coordinator.matrix_qa_join(manifest, observation.get("records"), observation.get("fixtures"), wire_ok)
        if joined.get("physical_result") != "pending" or joined.get("memory_result") != "pending":
            raise ValueError("uncalibrated matrix join claimed a physical result")
        results.append(joined)
    return results



def emit_retained_device_qa(run_dir, cases, reconnect, scroll, editor, inputs):
    """Render the retained candidate and gate status, never choosing a prior run."""
    from pathlib import Path
    run = Path(run_dir).resolve(strict=True)
    gate = json.loads((run / "primary-gate-status.json").read_text(encoding="utf-8"))
    if (not isinstance(gate, dict) or gate.get("run_id") != run.name
            or gate.get("evidence_source") not in ("synthetic", "physical")):
        raise ValueError("QA report lacks a same-run classified evidence source")
    candidate = Path(gate.get("candidate", ""))
    if candidate.is_symlink() or not candidate.is_file() or not candidate.resolve().is_relative_to(run):
        raise ValueError("QA candidate is not retained inside this run")
    document = json.loads(candidate.read_text(encoding="utf-8"))
    report = assemble_device_qa(gate.get("run_id"), gate["evidence_source"], document, gate,
                                cases, reconnect, scroll, editor, inputs)
    return write_device_qa(run, report)


def finalize_primary_evidence(run_dir, transcript, snapshot, signed, inspection, bundle, capture, atomic_json):
    """Retain the producer candidate, unchanged validator output and pending QA report."""
    from pathlib import Path
    run = Path(run_dir).resolve(strict=True)
    if (not isinstance(transcript, dict) or not isinstance(signed, dict) or not isinstance(inspection, dict)
            or transcript.get("source") not in ("synthetic", "physical") or inspection.get("source") != transcript.get("source")):
        raise ValueError("primary finalization inputs or evidence source are invalid")
    app_sha, fork_sha = signed.get("app_sha"), signed.get("fork_revision")
    if not isinstance(app_sha, str) or not isinstance(fork_sha, str):
        raise ValueError("signed build revisions are missing")
    if inspection.get("run_id") != run.name or type(inspection.get("pid")) is not int or inspection["pid"] <= 0:
        raise ValueError("primary inspection identity differs from the owned run")
    if transcript["source"] == "physical":
        import importlib.util
        from types import SimpleNamespace
        status_path = run / "device-inspections" / run.name / "coordinator-status.json"
        pulled = _qa_json(_qa_read_owned(status_path)[0])
        if not isinstance(pulled, dict) or pulled.get("run_id") != run.name or pulled.get("complete") is not True:
            raise ValueError("pulled device inspection is incomplete")
        spec = importlib.util.spec_from_file_location("history_device_postgate", Path(__file__).with_name("history_device_postgate.py"))
        module = importlib.util.module_from_spec(spec); spec.loader.exec_module(module)
        expected = {key:inspection.get(key) for key in ("run_id", "pid", "device", "end_sequence")}
        access = SimpleNamespace(_qa_root=_qa_root, _qa_read_owned=_qa_read_owned, _qa_json=_qa_json,
                                 PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED=PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED)
        module.verify_pulled_inspection(run, pulled.get("inspection"), expected, pulled.get("artifacts"), qa=access)
        device_receipt = _qa_json(_qa_read_owned(Path(pulled["inspection"]))[0])
        if any(inspection.get(key) != device_receipt.get(key) for key in ("trace_complete", "process_complete", "crash_complete")):
            raise ValueError("coordinator inspection differs from device evidence")
    inspection_path = run / "primary-inspection.json"
    if inspection_path.exists() or inspection_path.is_symlink():
        raise ValueError("primary inspection receipt already exists")
    atomic_json(inspection_path, inspection)
    if transcript["source"] == "physical":
        context = {"run":run, "qa":access, "capture":capture, "postgate":module, "signed":signed,
                   "snapshot":snapshot, "inspection":inspection, "app_sha":app_sha, "fork_sha":fork_sha}
        produced = bundle.produce_candidate(run, transcript, app_sha, fork_sha, physical_context=context)
    else:
        produced = bundle.produce_candidate(run, transcript, app_sha, fork_sha)
    gate = record_primary_gate(run, inspection.get("run_id"), inspection.get("pid"), produced["candidate"], snapshot,
                               signed, inspection, capture, atomic_json)
    report = None if gate.get("accepted") is True else emit_retained_device_qa(run, [], None, None, None, None)
    return {"validator_exit":produced["validator_exit"], "gate":gate, "report":str(report) if report is not None else None}


def next_post_gate_action(run_id, gate, scroll, inputs, editor, detach, reconnect, primary_end,
                          launch, device, cases, allocation, coordinator, validate_allocation, *, input_state=None, editor_state=None, scroll_state=None, reconnect_ready=False):
    """Select the next action without counting synthetic or out-of-order QA as physical."""
    if (not isinstance(run_id, str) or not isinstance(gate, dict) or gate.get("run_id") != run_id
            or not isinstance(cases, list)):
        raise ValueError("post-gate run identity is invalid")
    if (not PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED or gate.get("source") != "physical"
            or not coordinator.reconnect_gate_decision(run_id, gate)["prompt"]):
        return {"phase":"pending-primary", "owner_action":"wait for a verified primary gate", "automatic":None}
    def pending(action): return {"phase":"physical-qa", "owner_action":action, "automatic":None}
    def same_run(value):
        if not isinstance(value, dict) or value.get("run_id") != run_id:
            raise ValueError("post-gate evidence belongs to another run")
    if scroll is None:
        if scroll_state is not None:
            if not isinstance(scroll_state, dict) or not isinstance(scroll_state.get("events"), list):
                raise ValueError("physical scroll state is invalid")
            events = scroll_state["events"]
            if (len(events) >= 3 and all(isinstance(row, dict) for row in events)
                    and events[0].get("offset") == 0 and events[-1].get("offset") == 0
                    and any(type(row.get("offset")) is int and row["offset"] > 0 for row in events[1:-1])):
                if any(type(row.get("sequence")) is not int or row["sequence"] <= gate["last_sequence"] for row in events):
                    raise ValueError("physical scroll evidence predates the primary gate")
                coordinator.scroll_qa_join(run_id, scroll_state.get("terminal"), events, None)
                return {"phase":"physical-qa", "owner_action":"wait for the controller to ask the scroll confirmation", "automatic":"request-scroll-confirmation"}
        return pending("perform one touch-scroll sequence and press Jump to bottom")
    same_run(scroll)
    if scroll.get("physical_result") == "fail": raise ValueError("physical scroll confirmation failed")
    if scroll.get("physical_result") != "pass": return pending("confirm touch scrolling and Jump to bottom")
    if inputs is None:
        if input_state is None: return pending("wait while the helper arms the physical input capture")
        if not isinstance(input_state, dict): raise ValueError("physical input state is invalid")
        return {"phase":"physical-qa", **next_input_action(run_id, input_state.get("fixture"), input_state.get("controls"))}
    same_run(inputs)
    results = inputs.get("physical_results")
    if not isinstance(results, dict): raise ValueError("physical input confirmations are missing")
    keys = ("japanese", "hardware_keyboard", "candidate_cursor")
    if any(results.get(key) == "fail" for key in keys): raise ValueError("physical input confirmation failed")
    if any(results.get(key) != "pass" for key in keys): return pending("finish and confirm Japanese input, hardware keyboard and candidate/cursor bounds")
    if editor is None:
        if editor_state is None: return pending("wait while the helper prepares the live editor")
        if not isinstance(editor_state, dict): raise ValueError("editor state is invalid")
        return {"phase":"physical-qa", **next_editor_action(run_id, editor_state.get("spawned"), editor_state.get("fixture"),
                                                              editor_state.get("controls"), editor_state.get("events"))}
    same_run(editor)
    if editor.get("owner_rejected") is True: raise ValueError("physical editor confirmation failed")
    if (editor.get("observed_editor_entry") is not True or editor.get("observed_zero_history") is not True
            or editor.get("owner_confirmed") is not True):
        return pending("finish the live-editor return and confirm its screen")
    if detach is None: return pending("perform one separate disconnect and reconnect on the allocated target")
    if coordinator.reconnect_gate_decision(run_id, gate, detach).get("result") != "eligible":
        raise ValueError("reconnect detach does not follow the verified primary gate")
    if reconnect is None:
        if reconnect_ready is True:
            return {"phase":"physical-qa", "owner_action":"wait while the helper verifies and cleans its owned fixtures", "automatic":"finish-reconnect"}
        return pending("wait for the reconnect replay census and owned fixture cleanup")
    same_run(reconnect)
    if reconnect.get("result") != "complete": raise ValueError("reconnect replay or owned cleanup is incomplete")
    if not isinstance(launch, dict) or type(launch.get("pid")) is not int or launch["pid"] <= 0 or not isinstance(device, str) or not device:
        raise ValueError("owned primary process identity is missing")
    def ended(receipt, pid):
        return (isinstance(receipt, dict) and receipt.get("pid") == pid and receipt.get("device") == device
                and receipt.get("reason") == "post-inspection case transition"
                and receipt.get("complete") is True and receipt.get("exit_observed") is True)
    if primary_end is None:
        return {"phase":"matrix", "owner_action":"wait while the helper ends its inspected primary process", "automatic":"terminate-primary"}
    if not ended(primary_end, launch["pid"]): raise ValueError("primary owned process exit is not verified")
    expected = coordinator.matrix_cases(allocation, validate_allocation)
    if len(cases) > len(expected) or any(not isinstance(item, dict) for item in cases):
        raise ValueError("matrix case progress is invalid")
    for index, expected_case in enumerate(expected, 1):
        if index > len(cases):
            return {"phase":"matrix", "owner_action":"wait while the helper runs the next matrix case", "automatic":f"run-case-{index}"}
        case, manifest = cases[index - 1], expected_case["manifest"]
        if case.get("run_id") != manifest["run_id"]: raise ValueError("matrix case order or identity changed")
        case_launch, inspected, joined, case_end = (case.get(key) for key in ("launch", "inspection", "qa", "planned_end"))
        if not isinstance(case_launch, dict) or type(case_launch.get("pid")) is not int or case_launch["pid"] <= 0:
            raise ValueError("owned matrix process identity is missing")
        if inspected is None or joined is None:
            return {"phase":"matrix", "owner_action":"wait for matrix measurement and inspection", "automatic":None}
        if (not isinstance(inspected, dict) or inspected.get("pid") != case_launch["pid"] or inspected.get("device") != device
                or any(inspected.get(key) is not True for key in ("trace_complete", "process_complete", "crash_complete"))
                or not isinstance(joined, dict) or joined.get("run_id") != manifest["run_id"]):
            raise ValueError("matrix inspection or pane evidence is incomplete")
        if joined.get("memory_result") == "fail": raise ValueError("matrix memory measurement failed")
        if joined.get("memory_result") != "pass":
            return {"phase":"matrix", "owner_action":"wait for calibrated matrix memory evidence", "automatic":None}
        if case_end is None:
            return {"phase":"matrix", "owner_action":"wait while the helper ends its inspected case", "automatic":f"terminate-case-{index}"}
        if not ended(case_end, case_launch["pid"]): raise ValueError("matrix owned process exit is not verified")
    return {"phase":"qa-review", "owner_action":"wait for final QA review; editor alternate-screen mode remains unverified", "automatic":None}


def publish_matrix_prompt(run_dir, manifest, expected_core, readiness, coordinator, publish, *, wall_ns=None):
    """Publish only after the live trace and the immutable before-attach proof."""
    import time
    run = _qa_root(run_dir)
    if (not isinstance(manifest, dict) or manifest.get("run_id") != run.name or manifest.get("case") != "matrix"
            or not isinstance(manifest.get("host"), str) or not manifest["host"]
            or not isinstance(manifest.get("core_session"), str) or not manifest["core_session"]
            or not isinstance(readiness, dict)
            or any(readiness.get(key) is not True for key in ("ready", "calibrated", "physical_ready", "recorder_live"))):
        raise ValueError("matrix trace readiness or manifest is incomplete")
    receipt = run / "matrix-prompt-published.json"
    intent = run / "matrix-prompt-intent.json"
    if any(path.exists() or path.is_symlink() for path in (intent, receipt)):
        raise ValueError("matrix prompt already published or attempted")
    original, _ = coordinator.validate_connect_prompt(run, expected_core)
    _qa_write_once(intent, {"run_id":run.name, "host":manifest["host"], "core_session":manifest["core_session"]})
    publish({"run_id":run.name, "host":manifest["host"], "core_session":manifest["core_session"]})
    # Sample after publishing, so a tap racing publication is rejected conservatively.
    issued = (wall_ns or time.time_ns)()
    if type(issued) is not int or issued <= 0: raise ValueError("invalid matrix prompt clock")
    result = {"run_id":run.name, "connect_authorized":True, "issued_wall_ns":issued,
              "preconnect":original, "host":manifest["host"], "core_session":manifest["core_session"]}
    _qa_write_once(receipt, result)
    return result


def matrix_connect_decision(manifest, prompt, events, clock, elapsed_ms, timeout_ms):
    """Apply helper time = app time + offset; this predicate alone is not device evidence."""
    from decimal import Decimal, InvalidOperation
    if (not isinstance(manifest, dict) or not isinstance(prompt, dict) or not isinstance(events, list)
            or not isinstance(clock, dict) or type(elapsed_ms) is not int or type(timeout_ms) is not int
            or elapsed_ms < 0 or not 1 <= timeout_ms <= 7200000):
        raise ValueError("invalid matrix connection evidence")
    if (prompt.get("run_id") != manifest.get("run_id") or prompt.get("host") != manifest.get("host")
            or prompt.get("core_session") != manifest.get("core_session") or prompt.get("connect_authorized") is not True
            or type(prompt.get("issued_wall_ns")) is not int or prompt["issued_wall_ns"] <= 0
            or clock.get("calibrated") is not True or type(clock.get("offset_ns")) is not int
            or type(clock.get("uncertainty_ns")) is not int or clock["uncertainty_ns"] < 0):
        raise ValueError("matrix prompt or clock calibration is incomplete")
    requests = [row for row in events if isinstance(row, dict) and row.get("kind") == "qa-connect-request"]
    if not requests:
        return {"result":"incomplete" if elapsed_ms >= timeout_ms else "waiting", "reason":"connection timeout" if elapsed_ms >= timeout_ms else "awaiting connection"}
    if len(requests) != 1: raise ValueError("matrix connection request is ambiguous")
    event = requests[0]
    if (event.get("run_id") != manifest.get("run_id") or event.get("host") != manifest.get("host")
            or event.get("core_session") != manifest.get("core_session")):
        raise ValueError("matrix connection target differs from manifest")
    try:
        stamp = Decimal(str(event.get("time"))) * 1_000_000_000
        if not stamp.is_finite() or stamp <= 0: raise ValueError("invalid connection timestamp")
    except InvalidOperation as error:
        raise ValueError("invalid connection timestamp") from error
    if stamp + clock["offset_ns"] - clock["uncertainty_ns"] <= prompt["issued_wall_ns"]:
        raise ValueError("matrix connection is before or too close to the prompt")
    if elapsed_ms >= timeout_ms: return {"result":"incomplete", "reason":"connection timeout"}
    return {"result":"eligible", "reason":None}


QA_QUESTIONS = {
    "scroll": {"scroll":"Did touch scrolling and Jump to bottom feel correct?"},
    "editor": {"editor":"Did the live editor screen look correct after the return?"},
    "input": {"japanese":"Did Japanese composition and commit feel correct?",
              "hardware_keyboard":"Did hardware-keyboard input feel correct?",
              "candidate_cursor":"Did the cursor and IME candidate bounds match?"},
}


def _qa_root(run_dir):
    import os
    from pathlib import Path
    path = Path(run_dir)
    if path.is_symlink(): raise ValueError("QA run directory is a symlink")
    run = path.resolve(strict=True); meta = run.stat()
    if meta.st_uid != os.getuid() or meta.st_mode & 0o077:
        raise ValueError("QA run directory is not owner-only")
    return run


def _qa_read_owned(path):
    import os
    import stat
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(fd, "rb") as stream:
        meta = os.fstat(stream.fileno())
        if (not stat.S_ISREG(meta.st_mode) or meta.st_uid != os.getuid() or meta.st_mode & 0o077
                or meta.st_nlink != 1 or meta.st_size > 65536):
            raise ValueError("QA receipt is not an owner-only regular file")
        raw = stream.read(65537)
    current = path.lstat()
    identity = lambda item:(item.st_dev, item.st_ino, item.st_mtime_ns, item.st_size)
    if len(raw) > 65536 or identity(meta) != identity(current):
        raise ValueError("QA receipt was replaced while being read")
    return raw, identity(meta)


def _qa_json(raw):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result: raise ValueError("QA JSON contains a duplicate field")
            result[key] = value
        return result
    return json.loads(raw, object_pairs_hook=unique)


def _qa_write_once(path, value):
    import os
    import tempfile
    fd, temporary = tempfile.mkstemp(prefix=".qa-receipt-", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(value, stream, sort_keys=True); stream.write("\n"); stream.flush(); os.fsync(stream.fileno())
        os.link(temporary, path)
    finally:
        if os.path.exists(temporary): os.unlink(temporary)


def _physical_gate(gate, run_id):
    if (not PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED or not isinstance(gate, dict) or gate.get("run_id") != run_id
            or gate.get("source") != "physical" or gate.get("accepted") is not True
            or type(gate.get("validator_exit")) is not int or gate["validator_exit"] != 0
            or gate.get("crash_complete") is not True or type(gate.get("pid")) is not int or gate["pid"] <= 0
            or not isinstance(gate.get("launch_id"), str) or not gate["launch_id"]
            or type(gate.get("last_sequence")) is not int
            or gate["last_sequence"] <= 0):
        raise ValueError("physical primary gate is not verified")
    return "physical"


def create_qa_request(run_dir, kind, *, gate_verifier=None, wall_ns=None, monotonic_ns=None):
    """Publish one nonce-bound, gate-bound physical confirmation request."""
    import hashlib
    import os
    import re
    import secrets
    import time
    run = _qa_root(run_dir)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run.name): raise ValueError("invalid QA run identity")
    if kind not in QA_QUESTIONS: raise ValueError("unknown QA confirmation kind")
    request, seal, response, result = (run / f"qa-{kind}-{suffix}.json" for suffix in ("request", "seal", "response", "result"))
    if any(os.path.lexists(path) for path in (request, seal, response, result)):
        raise ValueError("QA confirmation has already started")
    gate_raw, gate_identity = _qa_read_owned(run / "gate-pass.json")
    source = (gate_verifier or _physical_gate)(_qa_json(gate_raw), run.name)
    if source not in ("physical", "synthetic"): raise ValueError("QA gate evidence source is invalid")
    now = (wall_ns or time.time_ns)()
    if type(now) is not int or now < gate_identity[2]: raise ValueError("QA request clock regressed behind gate receipt")
    issued_mono = (monotonic_ns or time.monotonic_ns)()
    if type(issued_mono) is not int or issued_mono < 0: raise ValueError("QA request monotonic time is invalid")
    payload = {"version":1, "run_id":run.name, "kind":kind, "nonce":secrets.token_hex(16),
               "gate_sha256":hashlib.sha256(gate_raw).hexdigest(), "issued_ns":now, "issued_mono_ns":issued_mono,
               "questions":QA_QUESTIONS[kind], "evidence_source":source}
    _qa_write_once(request, payload)
    request_raw, request_identity = _qa_read_owned(request)
    if request_identity[2] < gate_identity[2]: raise ValueError("QA request predates the gate receipt")
    _qa_write_once(seal, {"request_sha256":hashlib.sha256(request_raw).hexdigest(), "request_identity":list(request_identity),
                          "gate_sha256":payload["gate_sha256"], "gate_identity":list(gate_identity)})
    seal_raw, seal_identity = _qa_read_owned(seal)
    return dict(payload, _seal_sha256=hashlib.sha256(seal_raw).hexdigest(), _seal_identity=list(seal_identity))


def wait_qa_response(run_dir, kind, timeout, *, owner_handle=None, observe=None, heartbeat=None, monotonic=None, sleep=None, wall_ns=None):
    """Retain one controller response; no, stale data and timeout are terminal."""
    import hashlib
    import os
    import re
    import time
    run = _qa_root(run_dir)
    if kind not in QA_QUESTIONS or type(timeout) is not int or not 1 <= timeout <= 7200:
        raise ValueError("invalid QA confirmation wait")
    request, seal, response, result_path = (run / f"qa-{kind}-{suffix}.json" for suffix in ("request", "seal", "response", "result"))
    if os.path.lexists(result_path): raise ValueError("QA confirmation has already ended")
    now_mono, pause, now_wall = monotonic or time.monotonic, sleep or time.sleep, wall_ns or time.time_ns
    result = {"run_id":run.name, "kind":kind, "state":"incomplete", "answers":None, "error":None}
    try:
        request_raw, request_id = _qa_read_owned(request)
        seal_raw, seal_id = _qa_read_owned(seal)
        gate_raw, gate_id = _qa_read_owned(run / "gate-pass.json")
        item, binding = _qa_json(request_raw), _qa_json(seal_raw)
        if (not isinstance(owner_handle, dict) or owner_handle.get("_seal_sha256") != hashlib.sha256(seal_raw).hexdigest()
                or owner_handle.get("_seal_identity") != list(seal_id)
                or {key:value for key,value in owner_handle.items() if key not in ("_seal_sha256", "_seal_identity")} != item):
            raise ValueError("QA request owner handle is missing or changed")
        if (not isinstance(item, dict) or set(item) != {"version","run_id","kind","nonce","gate_sha256","issued_ns","issued_mono_ns","questions","evidence_source"}
                or item.get("version") != 1 or item.get("run_id") != run.name or item.get("kind") != kind
                or not isinstance(item.get("nonce"), str) or not re.fullmatch(r"[0-9a-f]{32}", item["nonce"])
                or item.get("questions") != QA_QUESTIONS[kind] or item.get("evidence_source") not in ("physical","synthetic")
                or type(item.get("issued_ns")) is not int or type(item.get("issued_mono_ns")) is not int
                or item["issued_mono_ns"] < 0 or request_id[2] < gate_id[2]
                or not isinstance(binding, dict) or set(binding) != {"request_sha256","gate_sha256","request_identity","gate_identity"}
                or binding.get("request_sha256") != hashlib.sha256(request_raw).hexdigest() or binding.get("request_identity") != list(request_id)
                or binding.get("gate_sha256") != hashlib.sha256(gate_raw).hexdigest() or binding.get("gate_identity") != list(gate_id)
                or item.get("gate_sha256") != binding["gate_sha256"]):
            raise ValueError("QA request or gate receipt was changed")
        gate_document = _qa_json(gate_raw)
        last_heartbeat = [None]
        def check_live():
            if item["evidence_source"] != "physical": return
            _physical_gate(gate_document, run.name)
            if not callable(observe) or not callable(heartbeat):
                raise ValueError("physical QA needs continuous observation and status heartbeat")
            sample = observe()
            if (not isinstance(sample, dict) or sample.get("run_id") != run.name or sample.get("pid") != gate_document["pid"]
                    or sample.get("calibrated") is not True or sample.get("running") is not True
                    or sample.get("fixture_current") is not True or sample.get("backgrounded") is not False):
                raise ValueError("physical QA process, fixture or foreground continuity failed")
            current = now_mono()
            if last_heartbeat[0] is None or current - last_heartbeat[0] >= 5:
                heartbeat(sample)
                last_heartbeat[0] = current
        started = item["issued_mono_ns"] / 1_000_000_000
        if now_mono() < started: raise ValueError("QA monotonic clock regressed")
        deadline = started + timeout
        check_live()
        while not os.path.lexists(response) and now_mono() < deadline:
            pause(min(0.2, max(0, deadline - now_mono())))
            check_live()
        if not os.path.lexists(response) or now_mono() >= deadline:
            raise ValueError("QA confirmation timed out")
        raw, response_id = _qa_read_owned(response)
        reply = _qa_json(raw)
        fields = {"version","run_id","kind","nonce","source","answers","decision_path","decision_sha256","answered_ns"}
        if (not isinstance(reply, dict) or set(reply) != fields or reply.get("version") != 1
                or reply.get("run_id") != run.name or reply.get("kind") != kind or reply.get("nonce") != item["nonce"]
                or reply.get("source") != "controller" or not isinstance(reply.get("answers"), dict)
                or set(reply["answers"]) != set(QA_QUESTIONS[kind])
                or any(type(value) is not bool for value in reply["answers"].values())
                or not isinstance(reply.get("decision_path"), str) or not reply["decision_path"].startswith("/")
                or any(ord(char) < 32 or ord(char) == 127 for char in reply["decision_path"])
                or ".." in __import__("pathlib").Path(reply["decision_path"]).parts
                or not isinstance(reply.get("decision_sha256"), str) or not re.fullmatch(r"[0-9a-f]{64}", reply["decision_sha256"])
                or type(reply.get("answered_ns")) is not int or reply["answered_ns"] <= item["issued_ns"]
                or reply["answered_ns"] > now_wall() + 5_000_000_000 or response_id[2] <= request_id[2]):
            raise ValueError("QA response identity, fields or ordering is invalid")
        check_live()
        if now_mono() >= deadline: raise ValueError("QA confirmation timed out during verification")
        if (_qa_read_owned(request) != (request_raw, request_id) or _qa_read_owned(seal) != (seal_raw, seal_id)
                or _qa_read_owned(run / "gate-pass.json") != (gate_raw, gate_id) or _qa_read_owned(response) != (raw, response_id)):
            raise ValueError("QA evidence was replaced during validation")
        result.update(state="confirmed" if all(reply["answers"].values()) else "failed", answers=reply["answers"],
                      evidence_source=item["evidence_source"], decision_path=reply["decision_path"],
                      decision_sha256=reply["decision_sha256"], answered_ns=reply["answered_ns"], nonce=item["nonce"],
                      gate_sha256=binding["gate_sha256"], gate_identity=list(gate_id),
                      request_sha256=binding["request_sha256"], request_identity=list(request_id),
                      response_sha256=hashlib.sha256(raw).hexdigest(), response_identity=list(response_id))
        if result["state"] == "failed": result["error"] = "owner rejected the physical QA item"
    except (OSError, ValueError, KeyError, TypeError, RuntimeError) as error:
        result["error"] = str(error)
    _qa_write_once(result_path, result)
    return result



def load_controller_answers(run_dir, kind):
    """Return only a same-run physical controller decision with unchanged source files."""
    import hashlib
    run = _qa_root(run_dir)
    if kind not in QA_QUESTIONS: raise ValueError("unknown QA confirmation kind")
    result_raw, _ = _qa_read_owned(run / f"qa-{kind}-result.json")
    result = _qa_json(result_raw)
    if (not PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED or not isinstance(result, dict)
            or result.get("run_id") != run.name or result.get("kind") != kind or result.get("evidence_source") != "physical"
            or result.get("state") not in ("confirmed", "failed") or not isinstance(result.get("answers"), dict)
            or set(result["answers"]) != set(QA_QUESTIONS[kind]) or any(type(value) is not bool for value in result["answers"].values())
            or (result["state"] == "confirmed") != all(result["answers"].values())):
        raise ValueError("QA answer is not a verified physical controller decision")
    for label, path in (("gate", run / "gate-pass.json"), ("request", run / f"qa-{kind}-request.json"),
                        ("response", run / f"qa-{kind}-response.json")):
        raw, identity = _qa_read_owned(path)
        if result.get(f"{label}_sha256") != hashlib.sha256(raw).hexdigest() or result.get(f"{label}_identity") != list(identity):
            raise ValueError("QA answer evidence was changed or replaced")
        if label == "gate": _physical_gate(_qa_json(raw), run.name)
    return dict(result["answers"])



def record_scroll_qa(run_dir, terminal, events, coordinator):
    run = _qa_root(run_dir)
    answers = load_controller_answers(run, "scroll")
    joined = coordinator.scroll_qa_join(run.name, terminal, events, answers["scroll"])
    _qa_write_once(run / "scroll-qa.json", joined)
    return joined


def record_input_qa(run_dir, spawned, fixture, coordinator):
    run = _qa_root(run_dir)
    answers = load_controller_answers(run, "input")
    joined = coordinator.input_qa_join(run.name, spawned, fixture, answers)
    _qa_write_once(run / "input-qa.json", joined)
    return joined


def record_editor_qa(run_dir, fixture, spawned, events, bundle):
    run = _qa_root(run_dir)
    answers = load_controller_answers(run, "editor")
    confirmation = {"run_id":run.name, "source":"controller", "confirmed":answers["editor"]}
    joined = bundle.editor_qa_join(run.name, fixture, spawned, events, confirmation)
    joined["owner_rejected"] = not answers["editor"]
    _qa_write_once(run / "editor-qa.json", joined)
    return joined


def post_gate_fixture_control(run_dir, manifest, spawned, fixture, action, events, capture, runner, *, event_cursor, gate_verifier=None):
    """Send one ordered control only to the original primary target fixture."""
    from pathlib import Path
    import re
    run = _qa_root(run_dir)
    gate_raw, gate_identity = _qa_read_owned(run / "gate-pass.json")
    gate = _qa_json(gate_raw)
    source = (gate_verifier or _physical_gate)(gate, run.name)
    if source not in ("physical", "synthetic") or not isinstance(manifest, dict) or not isinstance(spawned, dict) or not isinstance(fixture, dict):
        raise ValueError("post-gate fixture control lacks verified identity")
    ids, terminal = spawned.get("terminal_ids"), fixture.get("terminal")
    script = Path(manifest.get("fixture_script", ""))
    if (manifest.get("case") != "primary" or manifest.get("run_id") != run.name or spawned.get("run_id") != run.name
            or type(gate.get("last_sequence")) is not int or type(event_cursor) is not int or event_cursor < gate["last_sequence"]
            or type(gate.get("pid")) is not int or gate["pid"] <= 0 or spawned.get("pid") != gate["pid"]
            or not isinstance(gate.get("launch_id"), str) or not gate["launch_id"] or spawned.get("launch_id") != gate["launch_id"]
            or type(spawned.get("sequence")) is not int or not 0 < spawned["sequence"] < gate["last_sequence"]
            or fixture.get("run_id") != run.name or not isinstance(ids, list) or len(ids) != 5
            or any(not isinstance(value, str) or not value for value in ids) or len(set(ids)) != 5
            or terminal != ids[0] or fixture.get("error") is not None or fixture.get("emitted") != 60_000
            or not script.is_absolute() or ".." in script.parts or script.name != "history-fixture.py"
            or fixture.get("control_dir") != str(script.parent / f"fixture-{run.name}-0.control")):
        raise ValueError("post-gate fixture is not the original owned target")
    if action not in ("japanese", "hardware", "editor-start", "editor-stop"):
        raise ValueError("unknown post-gate fixture control")
    scroll = _qa_json(_qa_read_owned(run / "scroll-qa.json")[0])
    if (not isinstance(scroll, dict) or scroll.get("run_id") != run.name or scroll.get("terminal") != terminal
            or scroll.get("physical_result") != "pass"):
        raise ValueError("physical scroll confirmation must precede fixture input")
    observations = fixture.get("input_observations", [])
    if not isinstance(observations, list): raise ValueError("fixture input observation list is invalid")
    def valid_input(item):
        return (isinstance(item, dict) and type(item.get("bytes")) is int and 1 <= item["bytes"] <= 4096
                and isinstance(item.get("sha256"), str) and re.fullmatch(r"[0-9a-f]{64}", item["sha256"])
                and type(item.get("non_ascii")) is bool)
    if action == "japanese":
        if fixture.get("phase") != "idle" or observations: raise ValueError("Japanese input is not the next fixture action")
        sequence, operation = 3, "input"
    elif action == "hardware":
        if (fixture.get("phase") != "input-observed" or len(observations) != 1
                or not valid_input(observations[0]) or observations[0].get("non_ascii") is not True):
            raise ValueError("Japanese input evidence must precede hardware input")
        sequence, operation = 4, "input"
    else:
        input_qa = _qa_json(_qa_read_owned(run / "input-qa.json")[0])
        results = input_qa.get("physical_results") if isinstance(input_qa, dict) and input_qa.get("run_id") == run.name and input_qa.get("terminal") == terminal else None
        if (len(observations) != 2 or not all(valid_input(item) for item in observations)
                or observations[0].get("non_ascii") is not True or not isinstance(results, dict)
                or any(results.get(key) != "pass" for key in ("japanese", "hardware_keyboard", "candidate_cursor"))):
            raise ValueError("confirmed input QA must precede the live editor")
        if action == "editor-start":
            if fixture.get("phase") != "input-observed": raise ValueError("editor is not the next fixture action")
            sequence, operation = 5, "editor"
        else:
            if fixture.get("phase") != "editor" or fixture.get("editor_alt_entry") is not True:
                raise ValueError("owned editor alternate-screen entry is missing")
            if not isinstance(events, list) or any(not isinstance(row, dict) or row.get("run_id") != run.name for row in events):
                raise ValueError("editor return events are invalid")
            transitions = [row for row in events if row.get("kind") == "tab-transition"]
            tabs = spawned.get("tab_ids")
            visible = [row for row in events if row.get("kind") == "post-gate-visible" and row.get("terminal_id") == terminal]
            if (not isinstance(tabs, list) or len(tabs) != 2 or len(transitions) != 2 or len(visible) != 1
                    or (transitions[0].get("from"), transitions[0].get("to")) != (tabs[0], tabs[1])
                    or (transitions[1].get("from"), transitions[1].get("to")) != (tabs[1], tabs[0])
                    or any(type(row.get("sequence")) is not int for row in transitions + visible)
                    or not event_cursor < transitions[0]["sequence"] < transitions[1]["sequence"] < visible[0]["sequence"]
                    or visible[0].get("tab_id") != tabs[0] or visible[0].get("blank") is not False
                    or type(visible[0].get("history_rows")) is not int or visible[0]["history_rows"] != 0
                    or type(visible[0].get("offset")) is not int or visible[0]["offset"] != 0
                    or type(visible[0].get("connection_id")) is not int or visible[0]["connection_id"] <= 0
                    or visible[0]["connection_id"] != spawned.get("connection_id")
                    or any(row.get("connection_id") != visible[0]["connection_id"] for row in transitions)):
                raise ValueError("editor return and zero-history evidence are incomplete")
            sequence, operation = 6, "stop-editor"
    status = run / f"qa-control-{action}-status.json"
    if status.exists() or status.is_symlink(): raise ValueError("post-gate fixture control already attempted")
    command = ["python3", "-I", "-B", str(script), "control", "--control-dir", fixture["control_dir"],
               "--run-id", run.name, "--sequence", str(sequence), "--op", operation]
    import hashlib
    outcome = {"run_id":run.name, "action":action, "evidence_source":source, "event_cursor":event_cursor,
               "gate_sha256":hashlib.sha256(gate_raw).hexdigest(), "complete":False, "error":None}
    _qa_write_once(status, outcome)
    try:
        if _qa_read_owned(run / "gate-pass.json") != (gate_raw, gate_identity):
            raise ValueError("primary gate receipt changed before fixture control")
        capture.run_literal(manifest.get("host_exec_prefix"), command, run / f"qa-control-{action}-command.json", runner=runner)
        outcome["complete"] = True
    except (capture.CaptureError, OSError, ValueError) as error:
        outcome["error"] = str(error)
    capture.atomic_json(status, outcome)
    if not outcome["complete"]: raise ValueError(outcome["error"])
    return outcome


def next_input_action(run_id, fixture, controls):
    """Never ask for a physical input before its owned PTY reader is armed."""
    if not isinstance(fixture, dict) or fixture.get("run_id") != run_id or not isinstance(controls, dict):
        raise ValueError("input fixture state belongs to another run")
    if fixture.get("phase") == "failed": raise ValueError("input fixture failed")
    observations = fixture.get("input_observations", [])
    if not isinstance(observations, list) or len(observations) > 2:
        raise ValueError("physical input observation count is invalid")
    def sent(action):
        value = controls.get(action)
        if value is None: return False
        if (not isinstance(value, dict) or value.get("run_id") != run_id or value.get("action") != action
                or value.get("complete") is not True):
            raise ValueError("physical input control is incomplete")
        return True
    japanese, hardware = sent("japanese"), sent("hardware")
    if (observations and not japanese) or (len(observations) == 2 and not hardware) or (hardware and not observations):
        raise ValueError("physical input arrived without its owned control")
    phase = fixture.get("phase")
    if not observations:
        if not japanese:
            if phase != "idle": raise ValueError("fixture is not idle before Japanese input")
            return {"owner_action":"wait while the helper arms Japanese input", "automatic":"start-japanese-input"}
        if phase == "waiting-input": return {"owner_action":"perform one Japanese composition and commit", "automatic":None}
        if phase == "idle": return {"owner_action":"wait for Japanese input capture to arm", "automatic":None}
    elif len(observations) == 1:
        if not isinstance(observations[0], dict) or observations[0].get("non_ascii") is not True:
            raise ValueError("Japanese composition evidence is missing")
        if not hardware:
            if phase != "input-observed": raise ValueError("fixture is not ready for hardware input")
            return {"owner_action":"wait while the helper arms hardware-keyboard input", "automatic":"start-hardware-input"}
        if phase == "waiting-input": return {"owner_action":"perform one hardware-keyboard input sequence", "automatic":None}
        if phase == "input-observed": return {"owner_action":"wait for hardware input capture to arm", "automatic":None}
    elif phase == "input-observed":
        return {"owner_action":"wait for the controller to ask the input and cursor confirmation questions", "automatic":"request-input-confirmation"}
    raise ValueError("physical input fixture phase is inconsistent")


def next_editor_action(run_id, spawned, fixture, controls, events):
    """Wait for the real editor before asking for its single away/back pair."""
    if (not isinstance(spawned, dict) or spawned.get("run_id") != run_id or not isinstance(fixture, dict)
            or fixture.get("run_id") != run_id or not isinstance(controls, dict) or not isinstance(events, list)):
        raise ValueError("editor state belongs to another run")
    def sent(action):
        value = controls.get(action)
        if value is None: return False
        if (not isinstance(value, dict) or value.get("run_id") != run_id or value.get("action") != action
                or value.get("complete") is not True):
            raise ValueError("editor control is incomplete")
        return True
    started, stopped = sent("editor-start"), sent("editor-stop")
    phase = fixture.get("phase")
    if phase == "failed": raise ValueError("editor fixture failed")
    if stopped and not started: raise ValueError("editor stop has no owned start control")
    if not started:
        if phase != "input-observed": raise ValueError("fixture is not ready to start the editor")
        return {"owner_action":"wait while the helper starts its live editor", "automatic":"start-editor"}
    if phase == "input-observed": return {"owner_action":"wait for the live editor to start", "automatic":None}
    if phase == "editor-stopped":
        if not stopped: raise ValueError("editor stopped without the owned stop control")
        return {"owner_action":"wait for the controller to ask the editor-screen question", "automatic":"request-editor-confirmation"}
    if phase != "editor": raise ValueError("live editor fixture phase is inconsistent")
    if stopped: return {"owner_action":"wait for the owned editor to exit", "automatic":None}
    if fixture.get("editor_alt_entry") is not True: return {"owner_action":"wait for the editor screen", "automatic":None}
    if any(not isinstance(row, dict) or row.get("run_id") != run_id for row in events):
        raise ValueError("editor return events belong to another run")
    transitions = [row for row in events if row.get("kind") == "tab-transition"]
    visible = [row for row in events if row.get("kind") == "post-gate-visible" and row.get("terminal_id") == fixture.get("terminal")]
    tabs = spawned.get("tab_ids")
    if not isinstance(tabs, list) or len(tabs) != 2 or len(transitions) > 2 or len(visible) > 1:
        raise ValueError("editor return evidence is ambiguous")
    expected = [(tabs[0], tabs[1]), (tabs[1], tabs[0])]
    if any((row.get("from"), row.get("to")) != expected[index] for index, row in enumerate(transitions)):
        raise ValueError("unexpected editor tab selection")
    if not transitions: return {"owner_action":"select parking, then target once for the live editor", "automatic":None}
    if len(transitions) == 1: return {"owner_action":"select the target once to finish the editor return", "automatic":None}
    if not visible: return {"owner_action":"wait for the editor return observation", "automatic":None}
    return {"owner_action":"wait while the helper closes its owned editor", "automatic":"stop-editor"}


def status_after_gate(run_dir, progress, records, state):
    """Keep post-gate snapshots available after the owned trace has closed."""
    from datetime import datetime, timezone
    run = _qa_root(run_dir)
    gate_raw, _ = _qa_read_owned(run / "gate-pass.json")
    gate = _qa_json(gate_raw)
    _physical_gate(gate, run.name)
    endings = [row for row in records if isinstance(row, dict) and row.get("kind") == "run-end"] if isinstance(records, list) else []
    if (not isinstance(progress, dict) or progress.get("returns") != 20 or len(endings) != 1
            or endings[0].get("run_id") != run.name or endings[0].get("pid") != gate["pid"]
            or endings[0].get("launch_id") != gate["launch_id"] or endings[0].get("sequence") != gate["last_sequence"]
            or endings[0].get("completed_returns") != 20 or not isinstance(state, dict)):
        raise ValueError("post-gate snapshot does not match the accepted primary end")
    result = dict(state, phase="physical-qa", pane_counts=progress["pane_counts"], returns=20,
                  updated_at=datetime.now(timezone.utc).isoformat())
    if not result.get("owner_action"): result["owner_action"] = "wait for post-gate QA instructions"
    return result
