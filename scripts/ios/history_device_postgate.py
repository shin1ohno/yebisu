"""Bounded post-gate and matrix orchestration for the physical history run."""

from pathlib import Path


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
        fixtures = [item for item in fixtures if item.get("terminal") == ids[0]]
        if len(fixtures) != 1: raise ValueError("original host fixture receipt is missing or ambiguous")
        self.runtime.allocated_core_status(run, f"qa-{index:06d}", self.allocation,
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
                "spawned":spawned[0], "fixture":fixtures[0], "events":events, "event_cursor":cursor}


def require_primary_sample(sample, gate, run_id):
    if (not isinstance(sample, dict) or sample.get("run_id") != run_id or sample.get("pid") != gate["pid"]
            or sample.get("launch_id") != gate["launch_id"] or sample.get("calibrated") is not True
            or sample.get("running") is not True or sample.get("fixture_current") is not True
            or sample.get("backgrounded") is not False or not isinstance(sample.get("events"), list)
            or not isinstance(sample.get("spawned"), dict) or not isinstance(sample.get("fixture"), dict)
            or type(sample.get("event_cursor")) is not int):
        raise ValueError("post-gate app or fixture continuity is not verified")
    return sample


class PrimaryAdapter:
    """Translate retained receipts and host-shaped observations into QA actions."""

    def __init__(self, run_dir, manifest, sample, case_state, other_action, *, runtime, qa, coordinator, bundle, capture, runner):
        self.run = qa._qa_root(run_dir)
        self.manifest, self.sample, self.case_state, self.other_action = manifest, sample, case_state, other_action
        self.runtime, self.qa, self.coordinator, self.bundle, self.capture, self.runner = runtime, qa, coordinator, bundle, capture, runner
        self.last_primary = None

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
        if matrix.get("primary_end") is not None:
            if self.last_primary is None: raise ValueError("primary process ended without in-process QA state")
            for key, name in (("gate", "gate-pass.json"), ("scroll", "scroll-qa.json"), ("inputs", "input-qa.json"),
                              ("editor", "editor-qa.json"), ("reconnect", "reconnect-qa.json")):
                if self._file(name) != self.last_primary.get(key): raise ValueError("completed primary QA evidence changed")
            return {**self.last_primary, "primary_end":matrix["primary_end"], "cases":matrix["cases"]}
        sample = require_primary_sample(self.sample("state"), gate, self.run.name)
        events, target = sample["events"], sample["fixture"].get("terminal")
        scroll_events = [row for row in events if row.get("kind") in ("post-gate-visible", "post-gate-scroll") and row.get("terminal_id") == target]
        controls = {name:self._file(f"qa-control-{name}-status.json") for name in ("japanese", "hardware", "editor-start", "editor-stop")}
        editor_cursor = controls["editor-start"].get("event_cursor") if isinstance(controls["editor-start"], dict) else None
        editor_events = [row for row in events if type(editor_cursor) is int and row.get("sequence", 0) > editor_cursor
                         and row.get("kind") in ("tab-transition", "post-gate-visible")]
        detaches = [row for row in events if row.get("kind") == "qa-detach"]
        if len(detaches) > 1: raise ValueError("post-gate detach is ambiguous")
        state = {"gate":gate, "scroll":self._file("scroll-qa.json"), "inputs":self._file("input-qa.json"),
                "editor":self._file("editor-qa.json"), "detach":detaches[0] if detaches else None,
                "reconnect":self._file("reconnect-qa.json"), "primary_end":matrix.get("primary_end"),
                "launch":self._file("device-evidence/launch-status.json"), "cases":matrix["cases"],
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
        return self.other_action(action)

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
                input_state=state.get("input_state"), editor_state=state.get("editor_state"), scroll_state=state.get("scroll_state"))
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


