"""Bounded post-gate and matrix orchestration for the physical history run."""

from pathlib import Path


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
                result = {"run_id":run.name, "state":"review", "reason":None}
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


