"""Bounded post-gate and matrix orchestration for the physical history run."""

from pathlib import Path


REMOTE_TERMINATE = r'''
import importlib.util,json,sys
spec=importlib.util.spec_from_file_location("history_device_capture",sys.argv[1])
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
with open(sys.argv[2]+"/launch-status.json",encoding="utf-8") as stream: launch=json.load(stream)
if launch.get("pid")!=int(sys.argv[4]) or launch.get("complete") is not True: raise ValueError("owned launch PID changed")
validator=getattr(module,"validate_calibrated_process_exit",None)
print(json.dumps(module.terminate_after_inspection(sys.argv[2],sys.argv[3],exit_validator=validator),sort_keys=True))
'''


def terminate_remote_owned(run_dir, allocation, remote_run, run_id, device, pid, *, capture):
    """Ask the device host to end its own inspected PID and pull the exit proof."""
    import json
    import re
    run, remote = Path(run_dir).resolve(strict=True), Path(remote_run)
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or not remote.is_absolute() or ".." in remote.parts or tuple(remote.parts[-3:]) != ("target", "history-runs", run_id)
            or not isinstance(device, str) or not device or type(pid) is not int or pid <= 0):
        raise ValueError("owned termination target is invalid")
    destination = run / "device-inspections" / run_id
    if not destination.is_dir() or destination.is_symlink(): raise ValueError("device inspection directory is missing")
    module = remote.parents[2] / "scripts/ios/history_device_capture.py"
    command = ["python3", "-I", "-B", "-c", REMOTE_TERMINATE, str(module), str(remote), device, str(pid)]
    output = capture.run_literal(allocation["device_exec_prefix"], command, destination / "terminate-command.json", timeout=180)
    returned = json.loads(output)
    for name in ("planned-end.json", "processes-after-planned-end.json"):
        capture.pull_text(run, remote / name, destination / name, allocation["device_machine"], allocation["device_exec_prefix"])
    retained = json.loads((destination / "planned-end.json").read_text(encoding="utf-8"))
    if returned != retained or retained.get("pid") != pid or retained.get("device") != device:
        raise ValueError("owned termination output differs from retained proof")
    return retained


def physical_device_inspection(_run, _device, _pid, _artifacts):
    raise ValueError("device inspection parsers require real hardware calibration")


def inspect_device_evidence(run_dir, device, artifacts, inspect, *, qa, write_status, source="physical"):
    """On the device host, inspect and bind only its own trace/process/crash files."""
    import hashlib
    import os
    import stat
    run = qa._qa_root(run_dir)
    if source not in ("physical", "synthetic") or not isinstance(device, str) or not device:
        raise ValueError("device inspection identity is invalid")
    status = run / ("device-inspection-status.json" if source == "physical" else "device-inspection-synthetic-status.json")
    receipt = run / ("case-inspection.json" if (run / "case-status.json").is_file() else "primary-inspection.json")
    if source == "synthetic": receipt = run / "device-inspection-synthetic.json"
    if any(path.exists() or path.is_symlink() for path in (status, receipt)): raise ValueError("device inspection already attempted")
    qa._qa_write_once(status, {"run_id":run.name, "complete":False, "error":"device inspection interrupted"})
    outcome = {"run_id":run.name, "complete":False, "error":None, "source":source}
    try:
        if source == "physical" and not qa.PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED:
            raise ValueError("device inspection parsers are uncalibrated")
        launch_raw, launch_id = qa._qa_read_owned(run / "launch-status.json")
        identity_raw, identity_id = qa._qa_read_owned(run / "process-identity.json")
        launch, identity = qa._qa_json(launch_raw), qa._qa_json(identity_raw)
        if (not isinstance(launch, dict) or launch.get("complete") is not True or type(launch.get("pid")) is not int
                or launch["pid"] <= 0 or not isinstance(identity, dict) or identity.get("pid") != launch["pid"]
                or identity.get("device") != device or identity.get("calibrated") is not True
                or identity.get("bundle_id") != "com.shin1ohno.yebisu" or identity.get("executable") != "yebisu"):
            raise ValueError("device process identity is incomplete")
        if not isinstance(artifacts, dict) or set(artifacts) != {"trace", "process", "crashes"}:
            raise ValueError("device inspection artifact set is invalid")
        def digest_files():
            hashes = {}
            for label, name in artifacts.items():
                path = Path(name)
                if path.is_symlink() or not path.resolve(strict=True).is_relative_to(run): raise ValueError("device artifact is outside the owned run")
                fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
                with os.fdopen(fd, "rb") as stream:
                    before = os.fstat(stream.fileno())
                    if not stat.S_ISREG(before.st_mode) or before.st_uid != os.getuid() or before.st_mode & 0o077:
                        raise ValueError("device artifact is not owner-only")
                    digest = hashlib.sha256()
                    for chunk in iter(lambda:stream.read(1024 * 1024), b""): digest.update(chunk)
                    after = os.fstat(stream.fileno())
                current = path.lstat()
                ident = lambda item:(item.st_dev, item.st_ino, item.st_mtime_ns, item.st_size)
                if ident(before) != ident(after) or ident(before) != ident(current): raise ValueError("device artifact changed during inspection")
                hashes[label] = digest.hexdigest()
            return hashes
        hashes = digest_files()
        result = inspect(run, device, launch["pid"], dict(artifacts))
        if (not isinstance(result, dict) or result.get("run_id") != run.name or result.get("pid") != launch["pid"]
                or result.get("device") != device or type(result.get("end_sequence")) is not int or result["end_sequence"] <= 0
                or result.get("calibrated") is not True or any(result.get(key) is not True for key in ("trace_complete", "process_complete", "crash_complete"))
                or digest_files() != hashes or qa._qa_read_owned(run / "launch-status.json") != (launch_raw, launch_id)
                or qa._qa_read_owned(run / "process-identity.json") != (identity_raw, identity_id)):
            raise ValueError("device inspection evidence is incomplete or changed")
        document = {key:result[key] for key in ("run_id", "pid", "device", "end_sequence", "trace_complete", "process_complete", "crash_complete")}
        document.update(source=source, artifacts=hashes)
        qa._qa_write_once(receipt, document)
        outcome.update(complete=True, receipt=str(receipt))
    except (OSError, ValueError, KeyError, TypeError, RuntimeError) as error:
        outcome["error"] = str(error)
    write_status(status, outcome)
    return outcome


def verify_pulled_inspection(run_dir, receipt_path, expected, artifacts, *, qa):
    """Verify the independently produced device receipt and its pulled artifact bytes."""
    import hashlib
    import os
    import stat
    run = qa._qa_root(run_dir)
    path = Path(receipt_path)
    if path.is_symlink() or not path.resolve(strict=True).is_relative_to(run): raise ValueError("device inspection is outside the owned run")
    raw, identity = qa._qa_read_owned(path)
    receipt = qa._qa_json(raw)
    if (not isinstance(expected, dict) or not isinstance(receipt, dict) or receipt.get("source") != "physical"
            or any(receipt.get(key) != expected.get(key) for key in ("run_id", "pid", "device", "end_sequence"))
            or not isinstance(expected.get("run_id"), str) or not expected["run_id"]
            or type(expected.get("pid")) is not int or expected["pid"] <= 0
            or not isinstance(expected.get("device"), str) or not expected["device"]
            or type(expected.get("end_sequence")) is not int or expected["end_sequence"] <= 0
            or any(receipt.get(key) is not True for key in ("trace_complete", "process_complete", "crash_complete"))):
        raise ValueError("device inspection identity or completeness is invalid")
    if not isinstance(artifacts, dict) or set(artifacts) != {"trace", "process", "crashes"} or not isinstance(receipt.get("artifacts"), dict) or set(receipt["artifacts"]) != set(artifacts):
        raise ValueError("device inspection artifact set is invalid")
    fingerprints = []
    for label, filename in artifacts.items():
        artifact = Path(filename)
        if artifact.is_symlink() or not artifact.resolve(strict=True).is_relative_to(run): raise ValueError("device artifact is outside the owned run")
        fd = os.open(artifact, os.O_RDONLY | os.O_NOFOLLOW)
        with os.fdopen(fd, "rb") as stream:
            before = os.fstat(stream.fileno())
            if not stat.S_ISREG(before.st_mode) or before.st_uid != os.getuid() or before.st_mode & 0o077:
                raise ValueError("device artifact is not an owner-only regular file")
            digest = hashlib.sha256()
            for chunk in iter(lambda:stream.read(1024 * 1024), b""): digest.update(chunk)
            after = os.fstat(stream.fileno())
        current = artifact.lstat()
        if ((before.st_dev, before.st_ino, before.st_mtime_ns, before.st_size) != (after.st_dev, after.st_ino, after.st_mtime_ns, after.st_size)
                or (before.st_dev, before.st_ino, before.st_mtime_ns, before.st_size) != (current.st_dev, current.st_ino, current.st_mtime_ns, current.st_size)
                or digest.hexdigest() != receipt["artifacts"][label]):
            raise ValueError("device inspection artifact digest differs")
        fingerprints.append((artifact, (before.st_dev, before.st_ino, before.st_mtime_ns, before.st_size)))
    if qa._qa_read_owned(path) != (raw, identity): raise ValueError("device inspection changed during validation")
    return path, raw, identity, fingerprints


def authorize_termination(run_dir, receipt_path, expected, artifacts, terminate, *, qa, write_status):
    """Require both the local gate and pulled device evidence before one termination."""
    import re
    run = qa._qa_root(run_dir)
    if not isinstance(expected, dict) or not isinstance(expected.get("run_id"), str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", expected["run_id"]):
        raise ValueError("termination run identity is invalid")
    status = run / f"termination-authorization-{expected['run_id']}.json"
    if status.exists() or status.is_symlink(): raise ValueError("termination was already attempted")
    qa._qa_write_once(status, {"run_id":expected.get("run_id"), "complete":False, "error":"termination interrupted"})
    outcome = {"run_id":expected.get("run_id"), "complete":False, "error":None}
    try:
        gate_raw, gate_identity = qa._qa_read_owned(run / "gate-pass.json")
        gate = qa._qa_json(gate_raw)
        qa._physical_gate(gate, run.name)
        if expected["run_id"] == run.name and (expected.get("pid") != gate["pid"] or expected.get("end_sequence") != gate["last_sequence"]):
            raise ValueError("primary termination differs from the coordinator gate")
        path, raw, identity, fingerprints = verify_pulled_inspection(run, receipt_path, expected, artifacts, qa=qa)
        if qa._qa_read_owned(path) != (raw, identity) or qa._qa_read_owned(run / "gate-pass.json") != (gate_raw, gate_identity):
            raise ValueError("inspection or coordinator gate changed before termination")
        for artifact, fingerprint in fingerprints:
            current = artifact.lstat()
            if (current.st_dev, current.st_ino, current.st_mtime_ns, current.st_size) != fingerprint:
                raise ValueError("device artifact changed before termination")
        ended = terminate(expected["run_id"], expected["device"], expected["pid"])
        if (not isinstance(ended, dict) or ended.get("pid") != expected["pid"] or ended.get("device") != expected["device"]
                or ended.get("reason") != "post-inspection case transition" or ended.get("complete") is not True or ended.get("exit_observed") is not True):
            raise ValueError("owned process exit is not verified")
        outcome.update(complete=True, receipt=ended)
    except (OSError, ValueError, KeyError, TypeError, RuntimeError) as error:
        outcome["error"] = str(error)
    write_status(status, outcome)
    return outcome


def collect_device_inspection(run_dir, allocation, expected, remote_run, remote_artifacts, *, qa, capture, write_status):
    """Pull and verify device-local inspection before the coordinator builds its gate."""
    import json
    import re
    run = qa._qa_root(run_dir)
    run_id = expected.get("run_id") if isinstance(expected, dict) else None
    remote = Path(remote_run)
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or not remote.is_absolute() or ".." in remote.parts or remote.name != run_id
            or tuple(remote.parts[-3:]) != ("target", "history-runs", run_id)
            or not isinstance(remote_artifacts, dict) or set(remote_artifacts) != {"trace", "process", "crashes"}):
        raise ValueError("device inspection allocation is invalid")
    for path in remote_artifacts.values():
        item = Path(path)
        if not item.is_absolute() or ".." in item.parts or not item.is_relative_to(remote):
            raise ValueError("device inspection artifact escapes its run")
    parent = run / "device-inspections"
    parent.mkdir(mode=0o700, exist_ok=True)
    if parent.is_symlink() or parent.stat().st_uid != __import__("os").getuid() or parent.stat().st_mode & 0o077:
        raise ValueError("device inspection directory is not owner-only")
    destination = parent / run_id
    destination.mkdir(mode=0o700)
    outcome = {"run_id":run_id, "complete":False, "error":None}
    try:
        checkout = remote.parents[2]
        command = ["python3", "-I", "-B", str(checkout / "scripts/ios/history-device.py"), "device-inspection",
                   "--run-dir", str(remote), "--device", expected["device"]]
        for label in ("trace", "process", "crashes"): command.extend([f"--{label}", str(remote_artifacts[label])])
        output = capture.run_literal(allocation["device_exec_prefix"], command, destination / "command.json", timeout=600)
        result = json.loads(output)
        def pull(source, target):
            capture.pull_text(run, source, target, allocation["device_machine"], allocation["device_exec_prefix"])
        pull(remote / "device-inspection-status.json", destination / "status.json")
        retained = json.loads((destination / "status.json").read_text(encoding="utf-8"))
        if result != retained or result.get("run_id") != run_id or result.get("source") != "physical" or result.get("complete") is not True:
            raise ValueError("device inspection command and receipt differ or are incomplete")
        receipt_name = "primary-inspection.json" if run_id == run.name else "case-inspection.json"
        pull(remote / receipt_name, destination / "inspection.json")
        local = {}
        for label, source in remote_artifacts.items():
            local[label] = destination / f"{label}.txt"
            pull(Path(source), local[label])
        verify_pulled_inspection(run, destination / "inspection.json", expected, local, qa=qa)
        outcome.update(complete=True, inspection=str(destination / "inspection.json"),
                       artifacts={label:str(path) for label,path in local.items()})
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
    write_status(destination / "coordinator-status.json", outcome)
    return outcome


def inspect_and_terminate(run_dir, allocation, expected, remote_run, remote_artifacts, terminate=None, *, qa, capture, write_status):
    """Pull device evidence first; require the coordinator gate before termination."""
    result = collect_device_inspection(run_dir, allocation, expected, remote_run, remote_artifacts,
                                       qa=qa, capture=capture, write_status=write_status)
    if result.get("complete") is not True: return result
    run, remote = Path(run_dir).resolve(strict=True), Path(remote_run)
    if terminate is None:
        terminate = lambda case_id, device, pid:terminate_remote_owned(run, allocation, remote, case_id, device, pid, capture=capture)
    return authorize_termination(run, result["inspection"], expected, result["artifacts"], terminate, qa=qa, write_status=write_status)


class PrimarySampler:
    """Capture app, process and owned host-fixture evidence for each QA step."""

    def __init__(self, run_dir, allocation, device, pid, start_index, *, runtime, qa, coordinator, bundle, capture, runner):
        self.run = qa._qa_root(run_dir)
        self.allocation, self.device, self.pid, self.index = allocation, device, pid, start_index
        self.runtime, self.qa, self.coordinator, self.bundle, self.capture, self.runner = runtime, qa, coordinator, bundle, capture, runner
        self.manifest = runtime.app_manifest(allocation)
        self.namespace = bundle.validate_host_namespace(allocation)

    def __call__(self, action):
        import json
        self.index += 1
        index, run = self.index, self.run
        self.runtime.coordinate_snapshot(run, index, self.capture)
        destination = run / "snapshots" / f"{index:06d}"
        records = self.capture.parse_receipt_prefix(destination / "history.jsonl", run.name, self.pid)
        process = self.coordinator.collect_owned_process_sample(run, self.allocation, self.device, self.pid, index + 2, self.capture)
        gate = self.qa._qa_json(self.qa._qa_read_owned(run / "gate-pass.json")[0])
        self.qa._physical_gate(gate, run.name)
        spawned = [row for row in records if row.get("kind") == "fixture-spawned"]
        if len(spawned) != 1 or spawned[0].get("pid") != self.pid or spawned[0].get("launch_id") != gate["launch_id"]:
            raise ValueError("original fixture-spawned event is not unique")
        ids = spawned[0].get("terminal_ids")
        if not isinstance(ids, list) or not ids: raise ValueError("original fixture terminal is missing")
        fixtures = self.coordinator.read_host_fixtures(self.allocation, self.manifest, destination / "host-fixtures.json", self.capture, self.runner)
        target = [item for item in fixtures if item.get("terminal") == ids[0]]
        if len(target) != 1: raise ValueError("original host fixture receipt is missing or ambiguous")
        self.runtime.allocated_core_status(run, f"qa-{run.name}-{index:06d}", self.allocation,
                                           self.namespace["expected_host_core"]["core_id"], self.capture, self.runner)
        def cli(args, number):
            ns = self.namespace
            command = ["python3", "-I", "-B", "-c", self.coordinator.HOST_HC_COMMAND, ns["host_run_dir"],
                       ns["host_runtime_dir"], ns["host_state_dir"], ns["host_socket"], ns["core_session"], *args]
            return json.loads(self.capture.run_literal(self.allocation["host_exec_prefix"], command,
                              destination / f"owned-{number:03d}.json", runner=self.runner, timeout=40))
        listing = cli(["ls", "--json", "--label", f"yebisu.history.run={run.name}"], 0)
        rows = listing.get("terminals") if isinstance(listing, dict) else None
        if not isinstance(rows, list) or any(not isinstance(row, dict) or not isinstance(row.get("name"), str) for row in rows):
            raise ValueError("owned fixture inventory is invalid")
        details = [cli(["get", "--json", row["name"]], number) for number, row in enumerate(rows, 1)]
        plan = self.coordinator.owned_fixture_cleanup_plan(self.manifest, listing, details)
        current = [item for item in plan if item["index"] == 0 and item["address"] == ids[0] and item["state"] == "live"]
        cursor = gate["last_sequence"]
        editor_start = run / "qa-control-editor-start-status.json"
        if action in ("stop-editor", "request-editor-confirmation") and editor_start.is_file():
            cursor = self.qa._qa_json(self.qa._qa_read_owned(editor_start)[0])["event_cursor"]
        events = [row for row in records if type(row.get("sequence")) is int and row["sequence"] > cursor]
        if action == "request-scroll-confirmation":
            events = [row for row in events if row.get("kind") in ("post-gate-visible", "post-gate-scroll") and row.get("terminal_id") == ids[0]]
        elif action in ("stop-editor", "request-editor-confirmation"):
            events = [row for row in events if row.get("kind") in ("tab-transition", "post-gate-visible")]
        else:
            cursor = records[-1]["sequence"]
        return {"run_id":run.name, "pid":self.pid, "launch_id":gate["launch_id"],
                "calibrated":process.get("calibrated"), "running":process.get("running"),
                "fixture_current":len(current) == 1, "backgrounded":any(row.get("kind") == "qa-background" for row in records),
                "spawned":spawned[0], "fixture":target[0], "fixtures":fixtures, "events":events, "event_cursor":cursor}


def require_primary_sample(sample, gate, run_id):
    if (not isinstance(sample, dict) or sample.get("run_id") != run_id or sample.get("pid") != gate["pid"]
            or sample.get("launch_id") != gate["launch_id"] or sample.get("calibrated") is not True
            or sample.get("running") is not True or sample.get("fixture_current") is not True
            or sample.get("backgrounded") is not False or not isinstance(sample.get("events"), list)
            or not isinstance(sample.get("spawned"), dict) or not isinstance(sample.get("fixture"), dict)
            or type(sample.get("event_cursor")) is not int):
        raise ValueError("post-gate app or fixture continuity is not verified")
    return sample


def complete_reconnect(run_dir, allocation, sample, *, qa, coordinator, runtime, bundle, capture, runner=None):
    """Validate the same-fixture replay before cleaning only the owned fixtures."""
    run = qa._qa_root(run_dir)
    gate_raw, gate_id = qa._qa_read_owned(run / "gate-pass.json")
    gate = qa._qa_json(gate_raw); qa._physical_gate(gate, run.name)
    evidence = require_primary_sample(sample("state"), gate, run.name)
    args = (gate, evidence["spawned"], evidence["events"], evidence.get("fixtures"))
    proof = coordinator.reconnect_qa_join(*args, {"run_id":run.name, "complete":True}, bundle.observed_wire_ok, bundle.wire_continuous)
    if proof.get("result") != "complete": raise ValueError("reconnect replay is not verified")
    if qa._qa_read_owned(run / "gate-pass.json") != (gate_raw, gate_id): raise ValueError("primary gate changed before fixture cleanup")
    cleanup = runtime.cleanup_fixtures(run, allocation, runtime.app_manifest(allocation), capture, runner)
    return coordinator.record_reconnect_qa(run, *args, cleanup, bundle.observed_wire_ok, bundle.wire_continuous, runtime.atomic_json)


class MatrixLifecycle:
    """Keep the primary exit and each fresh case ordered in this one process."""

    def __init__(self, run_dir, allocation, device, sample, case_factory, *, qa, coordinator, runtime, bundle, capture, runner):
        self.run = qa._qa_root(run_dir)
        self.allocation, self.device, self.sample, self.case_factory = allocation, device, sample, case_factory
        self.qa, self.coordinator, self.runtime, self.bundle, self.capture, self.runner = qa, coordinator, runtime, bundle, capture, runner
        self.primary_end, self.cases = None, []

    def read_state(self):
        return {"primary_end":self.primary_end, "cases":list(self.cases)}

    def perform(self, action):
        import re
        if action == "finish-reconnect":
            return complete_reconnect(self.run, self.allocation, self.sample, qa=self.qa, coordinator=self.coordinator,
                                      runtime=self.runtime, bundle=self.bundle, capture=self.capture, runner=self.runner)
        gate = self.qa._qa_json(self.qa._qa_read_owned(self.run / "gate-pass.json")[0])
        self.qa._physical_gate(gate, self.run.name)
        if action == "terminate-primary":
            if self.primary_end is not None: raise ValueError("primary termination was already completed")
            status = self.qa._qa_json(self.qa._qa_read_owned(self.run / "device-inspections" / self.run.name / "coordinator-status.json")[0])
            if not isinstance(status, dict) or status.get("run_id") != self.run.name or status.get("complete") is not True:
                raise ValueError("pulled primary inspection is incomplete")
            expected = {"run_id":self.run.name, "pid":gate["pid"], "device":self.device, "end_sequence":gate["last_sequence"]}
            remote = self.allocation["device_run_dir"]
            callback = lambda run_id, device, pid:terminate_remote_owned(self.run, self.allocation, remote, run_id, device, pid, capture=self.capture)
            result = authorize_termination(self.run, status.get("inspection"), expected, status.get("artifacts"), callback,
                                           qa=self.qa, write_status=self.runtime.atomic_json)
            if result.get("complete") is not True: raise ValueError(result.get("error") or "primary process exit is incomplete")
            self.primary_end = result["receipt"]
            return result
        match = re.fullmatch(r"run-case-([1-5])", action)
        if not match or int(match.group(1)) != len(self.cases) + 1 or self.primary_end is None:
            raise ValueError("matrix action is out of order")
        index = int(match.group(1)); selected = self.runtime.matrix_cases(self.allocation)[index - 1]
        self.runtime.coordinate_matrix_case(self.run, index, self.capture)
        case = self.run / "matrix" / selected["manifest"]["run_id"]
        adapter, clock = self.case_factory(case, selected)
        result = drive_matrix_case(self.run, case, selected["manifest"], self.device, adapter, qa=self.qa,
                                   coordinator=self.coordinator, write_status=self.runtime.atomic_json, clock=clock)
        if result.get("state") != "complete": raise ValueError(result.get("error") or "matrix case is incomplete")
        self.cases.append(result)
        return result


class PrimaryAdapter:
    """Translate retained receipts and host-shaped observations into QA actions."""

    def __init__(self, run_dir, manifest, sample, case_state, other_action, *, runtime, qa, coordinator, bundle, capture, runner):
        self.run = qa._qa_root(run_dir)
        self.manifest, self.sample, self.case_state, self.other_action = manifest, sample, case_state, other_action
        self.runtime, self.qa, self.coordinator, self.bundle, self.capture, self.runner = runtime, qa, coordinator, bundle, capture, runner
        self.last_primary = None
        self.fixtures_cleaned = False

    def _file(self, name):
        path = self.run / name
        if not path.exists() and not path.is_symlink(): return None
        return self.qa._qa_json(self.qa._qa_read_owned(path)[0])

    def _gate(self):
        gate = self._file("gate-pass.json")
        self.qa._physical_gate(gate, self.run.name)
        return gate

    def read_state(self):
        gate = self._gate()
        matrix = self.case_state()
        if not isinstance(matrix, dict) or not isinstance(matrix.get("cases"), list): raise ValueError("matrix state is invalid")
        if self.fixtures_cleaned or matrix.get("primary_end") is not None:
            if self.last_primary is None: raise ValueError("primary process ended without in-process QA state")
            for key, name in (("gate", "gate-pass.json"), ("scroll", "scroll-qa.json"), ("inputs", "input-qa.json"),
                              ("editor", "editor-qa.json"), ("reconnect", "reconnect-qa.json")):
                if self._file(name) != self.last_primary.get(key): raise ValueError("completed primary QA evidence changed")
            return {**self.last_primary, "primary_end":matrix.get("primary_end"), "cases":matrix["cases"]}
        sample = require_primary_sample(self.sample("state"), gate, self.run.name)
        events, target = sample["events"], sample["fixture"].get("terminal")
        scroll_events = [row for row in events if row.get("kind") in ("post-gate-visible", "post-gate-scroll") and row.get("terminal_id") == target]
        controls = {name:self._file(f"qa-control-{name}-status.json") for name in ("japanese", "hardware", "editor-start", "editor-stop")}
        editor_cursor = controls["editor-start"].get("event_cursor") if isinstance(controls["editor-start"], dict) else None
        editor_events = [row for row in events if type(editor_cursor) is int and row.get("sequence", 0) > editor_cursor
                         and row.get("kind") in ("tab-transition", "post-gate-visible")]
        detaches = [row for row in events if row.get("kind") == "qa-detach"]
        if len(detaches) > 1: raise ValueError("post-gate detach is ambiguous")
        reconnect_ready = False
        if detaches and any(row.get("kind") == "reconnect-end" for row in events):
            proof = self.coordinator.reconnect_qa_join(gate, sample["spawned"], events, sample.get("fixtures"),
                {"run_id":self.run.name, "complete":True}, self.bundle.observed_wire_ok, self.bundle.wire_continuous)
            reconnect_ready = proof.get("result") == "complete"
        state = {"gate":gate, "scroll":self._file("scroll-qa.json"), "inputs":self._file("input-qa.json"),
                "editor":self._file("editor-qa.json"), "detach":detaches[0] if detaches else None,
                "reconnect":self._file("reconnect-qa.json"), "primary_end":matrix.get("primary_end"),
                "launch":self._file("device-evidence/launch-status.json"), "cases":matrix["cases"], "reconnect_ready":reconnect_ready,
                "scroll_state":{"terminal":target, "events":scroll_events},
                "input_state":{"fixture":sample["fixture"], "controls":controls},
                "editor_state":{"spawned":sample["spawned"], "fixture":sample["fixture"], "controls":controls, "events":editor_events}}
        self.last_primary = state
        return state

    def perform(self, action):
        if action in ("start-japanese-input", "start-hardware-input", "start-editor", "stop-editor",
                      "request-scroll-confirmation", "request-input-confirmation", "request-editor-confirmation"):
            return perform_primary_action(self.run, action, self.manifest, self.sample,
                lambda:require_primary_sample(self.sample("heartbeat"), self._gate(), self.run.name), self.heartbeat,
                qa=self.qa, coordinator=self.coordinator, bundle=self.bundle, capture=self.capture, runner=self.runner)
        result = self.other_action(action)
        if action == "finish-reconnect":
            joined = self._file("reconnect-qa.json")
            if self.last_primary is None or not isinstance(joined, dict) or joined.get("result") != "complete":
                raise ValueError("reconnect cleanup did not produce its verified receipt")
            self.last_primary["reconnect"] = joined
            self.fixtures_cleaned = True
        return result

    def publish(self, decision):
        from datetime import datetime, timezone
        state = self.runtime.status(self.run)
        state.update(phase=decision["phase"], owner_action=decision["owner_action"], failure=None,
                     updated_at=datetime.now(timezone.utc).isoformat())
        self.runtime.atomic_json(self.run / "run-status.json", state)

    def heartbeat(self, _sample=None):
        from datetime import datetime, timezone
        state = self.runtime.status(self.run)
        state["updated_at"] = datetime.now(timezone.utc).isoformat()
        self.runtime.atomic_json(self.run / "run-status.json", state)

    def finish(self, state):
        return self.qa.emit_retained_device_qa(self.run, [case["qa"] for case in state["cases"]],
            state["reconnect"], state["scroll"], state["editor"], state["inputs"])


def perform_primary_action(run_dir, action, manifest, sample, observe, heartbeat, *, qa, coordinator, bundle, capture, runner=None):
    """Apply one owner-confirmed QA action to the original, observed fixture."""
    run = qa._qa_root(run_dir)
    gate = qa._qa_json(qa._qa_read_owned(run / "gate-pass.json")[0])
    qa._physical_gate(gate, run.name)
    def verified_sample():
        return require_primary_sample(sample(action), gate, run.name)
    snapshot = verified_sample()
    controls = {"start-japanese-input":"japanese", "start-hardware-input":"hardware",
                "start-editor":"editor-start", "stop-editor":"editor-stop"}
    if action in controls:
        return qa.post_gate_fixture_control(run, manifest, snapshot["spawned"], snapshot["fixture"], controls[action],
            snapshot["events"], capture, runner, event_cursor=snapshot["event_cursor"])
    confirmations = {"request-scroll-confirmation":"scroll", "request-input-confirmation":"input",
                     "request-editor-confirmation":"editor"}
    if action not in confirmations: raise ValueError("unknown primary QA action")
    kind = confirmations[action]
    handle = qa.create_qa_request(run, kind)
    response = qa.wait_qa_response(run, kind, 300, owner_handle=handle, observe=observe, heartbeat=heartbeat)
    if response.get("state") not in ("confirmed", "failed"):
        raise ValueError(response.get("error") or "physical QA confirmation is incomplete")
    snapshot = verified_sample()
    if kind == "scroll":
        return qa.record_scroll_qa(run, snapshot["fixture"]["terminal"], snapshot["events"], coordinator)
    if kind == "input": return qa.record_input_qa(run, snapshot["spawned"], snapshot["fixture"], coordinator)
    return qa.record_editor_qa(run, snapshot["fixture"], snapshot["spawned"], snapshot["events"], bundle)


def drive_postgate(run_dir, allocation, device, adapter, *, qa, coordinator, validate_allocation,
                   write_status, timeout=7200, monotonic=None, sleep=None):
    """Drive the verified physical QA sequence once, retaining interrupted state."""
    import time
    run = qa._qa_root(run_dir)
    now, pause = monotonic or time.monotonic, sleep or time.sleep
    if type(timeout) is not int or not 1 <= timeout <= 7200: raise ValueError("invalid post-gate timeout")
    status_path = run / "postgate-status.json"
    if status_path.exists() or status_path.is_symlink(): raise ValueError("post-gate run already attempted")
    qa._qa_write_once(status_path, {"run_id":run.name, "state":"running", "reason":None})
    try:
        gate_raw, gate_identity = qa._qa_read_owned(run / "gate-pass.json")
        gate = qa._qa_json(gate_raw)
        qa._physical_gate(gate, run.name)
        deadline, completed_actions, published, next_heartbeat = now() + timeout, set(), None, None
        while (current := now()) < deadline:
            if qa._qa_read_owned(run / "gate-pass.json") != (gate_raw, gate_identity):
                raise ValueError("primary gate receipt was changed")
            state = adapter.read_state()
            if not isinstance(state, dict) or state.get("gate") != gate:
                raise ValueError("post-gate state does not match the verified gate")
            decision = qa.next_post_gate_action(run.name, gate, state.get("scroll"), state.get("inputs"),
                state.get("editor"), state.get("detach"), state.get("reconnect"), state.get("primary_end"),
                state.get("launch"), device, state.get("cases"), allocation, coordinator, validate_allocation,
                input_state=state.get("input_state"), editor_state=state.get("editor_state"), scroll_state=state.get("scroll_state"),
                reconnect_ready=state.get("reconnect_ready", False))
            if decision["phase"] == "qa-review":
                report = Path(adapter.finish(state))
                if report.is_symlink() or not report.is_file() or not report.resolve().is_relative_to(run):
                    raise ValueError("post-gate report is not retained in the owned run")
                result = {"run_id":run.name, "state":"review", "reason":None, "report":str(report)}
                break
            action = decision.get("automatic")
            if action:
                if action in completed_actions: raise ValueError("post-gate action did not advance")
                adapter.perform(action)
                completed_actions.add(action)
            if decision != published:
                adapter.publish(decision)
                published = decision
            if next_heartbeat is None or current >= next_heartbeat:
                adapter.heartbeat()
                write_status(status_path, {"run_id":run.name, "state":"running", "reason":None})
                next_heartbeat = current + 5
            pause(min(0.2, max(0, deadline - current)))
        else:
            result = {"run_id":run.name, "state":"incomplete", "reason":"post-gate run timed out"}
    except (OSError, ValueError, KeyError, TypeError, RuntimeError) as error:
        result = {"run_id":run.name, "state":"incomplete", "reason":str(error)}
    write_status(status_path, result)
    return result


def wait_matrix_connect(run_dir, manifest, expected_core, readiness, clock, observe, publish, *,
                        qa, coordinator, write_status, monotonic=None, sleep=None, wall_ns=None, timeout_ms=120000):
    """Wait once for the owner's verified post-prompt connection request."""
    import time
    run = Path(run_dir).resolve(strict=True)
    now, pause = monotonic or time.monotonic, sleep or time.sleep
    result_path = run / "matrix-connect-status.json"
    if result_path.exists() or result_path.is_symlink(): raise ValueError("matrix connection already attempted")
    qa._qa_write_once(result_path, {"run_id":run.name, "result":"incomplete", "reason":"connection attempt interrupted"})
    try:
        if (not isinstance(clock, dict) or clock.get("calibrated") is not True
                or type(clock.get("offset_ns")) is not int or type(clock.get("uncertainty_ns")) is not int
                or clock["uncertainty_ns"] < 0 or type(timeout_ms) is not int or not 1 <= timeout_ms <= 7200000):
            raise ValueError("matrix clock is uncalibrated")
        if any(isinstance(row, dict) and row.get("kind") == "qa-connect-request" for row in observe()):
            raise ValueError("matrix connection request preceded the prompt")
        prompt = qa.publish_matrix_prompt(run, manifest, expected_core, readiness, coordinator, publish, wall_ns=wall_ns)
        started = now()
        while True:
            elapsed = int((now() - started) * 1000)
            decision = qa.matrix_connect_decision(manifest, prompt, observe(), clock, elapsed, timeout_ms)
            if decision["result"] != "waiting": break
            pause(min(0.2, max(0, (timeout_ms - elapsed) / 1000)))
        result = {"run_id":run.name, **decision}
    except (OSError, ValueError, KeyError, TypeError) as error:
        result = {"run_id":run.name, "result":"incomplete", "reason":str(error)}
    write_status(result_path, result)
    return result


def drive_matrix_case(primary_dir, case_dir, manifest, device, adapter, *, qa, coordinator, write_status,
                      clock, source="physical", monotonic=None, sleep=None, wall_ns=None):
    """Run one case in order; synthetic exercises never become physical results."""
    primary, case = qa._qa_root(primary_dir), qa._qa_root(case_dir)
    manifest = coordinator.validate_app_manifest(manifest)
    if manifest.get("case") != "matrix" or case.name != manifest.get("run_id") or source not in ("physical", "synthetic"):
        raise ValueError("matrix case identity is invalid")
    status = case / "matrix-driver-status.json"
    if status.exists() or status.is_symlink(): raise ValueError("matrix case already attempted")
    qa._qa_write_once(status, {"run_id":case.name, "state":"incomplete", "error":"matrix driver interrupted", "source":source})
    outcome = {"run_id":case.name, "state":"incomplete", "error":None, "source":source}
    try:
        gate = qa._qa_json(qa._qa_read_owned(primary / "gate-pass.json")[0])
        qa._physical_gate(gate, primary.name)
        launch = adapter.launch_receipt()
        if not isinstance(launch, dict) or launch.get("complete") is not True or type(launch.get("pid")) is not int or launch["pid"] <= 0:
            raise ValueError("matrix app launch is not verified")
        readiness = adapter.start_trace(launch)
        if not isinstance(readiness, dict) or any(readiness.get(key) is not True for key in ("ready", "calibrated", "physical_ready", "recorder_live")):
            raise ValueError("matrix trace is not ready")
        expected_core = adapter.prepare_before_attach(readiness)
        connected = wait_matrix_connect(case, manifest, expected_core, readiness, clock, adapter.observe, adapter.publish,
            qa=qa, coordinator=coordinator, write_status=write_status, monotonic=monotonic, sleep=sleep, wall_ns=wall_ns)
        if connected.get("result") != "eligible": raise ValueError(connected.get("reason") or "matrix connection is incomplete")
        captured = adapter.capture_after_connection()
        if not isinstance(captured, dict) or not isinstance(captured.get("records"), list) or not isinstance(captured.get("fixtures"), list):
            raise ValueError("matrix capture evidence is incomplete")
        records = captured["records"]
        starts = [row for row in records if isinstance(row, dict) and row.get("kind") == "run-start"]
        ends = [row for row in records if isinstance(row, dict) and row.get("kind") == "run-end"]
        if (len(starts) != 1 or len(ends) != 1 or starts[0].get("run_id") != case.name
                or starts[0].get("pid") != launch["pid"] or not isinstance(starts[0].get("launch_id"), str)
                or not starts[0]["launch_id"] or ends[0].get("sequence") != captured.get("end_sequence")
                or any(not isinstance(row, dict) or row.get("run_id") != case.name or row.get("pid") != launch["pid"]
                       or row.get("launch_id") != starts[0]["launch_id"] for row in records)):
            raise ValueError("matrix capture belongs to a different app launch")
        joined = coordinator.matrix_qa_join(manifest, captured["records"], captured["fixtures"], adapter.wire_ok)
        if not isinstance(joined, dict) or joined.get("run_id") != case.name or joined.get("physical_result") != "pending":
            raise ValueError("matrix pane join is invalid")
        measurement, inspection = adapter.measure_and_inspect(captured)
        expected = {"run_id":case.name, "pid":launch["pid"], "device":device, "end_sequence":captured.get("end_sequence")}
        if not isinstance(inspection, dict): raise ValueError("matrix device inspection is missing")
        _, raw, _, _ = verify_pulled_inspection(primary, inspection.get("receipt"), expected, inspection.get("artifacts"), qa=qa)
        receipt = qa._qa_json(raw)
        if (not isinstance(measurement, dict) or measurement.get("run_id") != case.name or measurement.get("pid") != launch["pid"]
                or measurement.get("source") != source or measurement.get("calibrated") is not True or measurement.get("complete") is not True
                or measurement.get("metric") not in ("physical_footprint", "rss") or type(measurement.get("sample_count")) is not int
                or measurement["sample_count"] < 2 or type(measurement.get("baseline_bytes")) is not int
                or type(measurement.get("peak_bytes")) is not int or not 0 < measurement["baseline_bytes"] <= measurement["peak_bytes"]
                or measurement.get("trace_sha256") != receipt["artifacts"]["trace"]):
            raise ValueError("matrix memory measurement is incomplete or not bound to the trace")
        if source == "synthetic":
            joined.update(memory_result="pending", physical_result="pending", measurement=measurement)
            outcome.update(state="synthetic", launch=launch, inspection=receipt, qa=joined, planned_end=None)
        else:
            ended = authorize_termination(primary, inspection["receipt"], expected, inspection["artifacts"], adapter.terminate,
                                          qa=qa, write_status=write_status)
            if ended.get("complete") is not True: raise ValueError(ended.get("error") or "matrix process exit is incomplete")
            joined.update(memory_result="pass", physical_result="pass", measurement=measurement)
            outcome.update(state="complete", launch=launch, inspection=receipt, qa=joined, planned_end=ended["receipt"])
    except (OSError, ValueError, KeyError, TypeError, RuntimeError) as error:
        outcome["error"] = str(error)
    write_status(status, outcome)
    return outcome


