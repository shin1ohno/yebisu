"""Normalized schema-2 reduction and fail-closed physical provenance checks."""

import re


def verify_calibrated_device_evidence(_run, _transcript, _receipt, _artifacts):
    """The real adapter must verify raw mappings and the metric choice made before attachment."""
    raise ValueError("physical trace, process and crash adapters are uncalibrated")


def physical_candidate(transcript, context, helpers):
    """Refuse physical assembly without same-run raw evidence and calibrated provenance."""
    from pathlib import Path
    EvidenceError = helpers.EvidenceError
    if not isinstance(transcript, dict) or transcript.get("source") != "physical":
        raise EvidenceError("physical producer refuses synthetic evidence")
    if not isinstance(context, dict) or any(key not in context for key in ("run", "qa", "capture", "postgate", "signed", "snapshot", "inspection", "app_sha", "fork_sha")):
        raise EvidenceError("physical producer context is incomplete")
    qa, capture, postgate = context["qa"], context["capture"], context["postgate"]
    if qa.PHYSICAL_EVIDENCE_ADAPTERS_CALIBRATED is not True:
        raise EvidenceError("physical evidence adapters are uncalibrated")
    try:
        run = qa._qa_root(context["run"])
        signed, inspection = context["signed"], context["inspection"]
        signed_raw, signed_id = qa._qa_read_owned(run / "device-evidence/build/build-signed.json")
        bootstrap_raw, bootstrap_id = qa._qa_read_owned(run / "bootstrap-status.json")
        manifest_raw, manifest_id = qa._qa_read_owned(run / "manifest.json")
        launch_raw, launch_id = qa._qa_read_owned(run / "device-evidence/launch-status.json")
        retained_signed, bootstrap = qa._qa_json(signed_raw), qa._qa_json(bootstrap_raw)
        manifest, launch = qa._qa_json(manifest_raw), qa._qa_json(launch_raw)
        if (not isinstance(signed, dict) or signed != retained_signed or transcript.get("signed") != signed
                or not isinstance(bootstrap, dict) or bootstrap.get("complete") is not True
                or not isinstance(bootstrap.get("device"), dict) or bootstrap["device"].get("type") != "iPad"
                or not isinstance(manifest, dict) or manifest.get("run_id") != run.name
                or manifest.get("expected_app_sha") != context["app_sha"] or manifest.get("expected_fork_sha") != context["fork_sha"]
                or any(not isinstance(context[key], str) or not re.fullmatch(r"[0-9a-f]{40}", context[key]) for key in ("app_sha", "fork_sha"))
                or signed.get("app_sha") != context["app_sha"] or signed.get("fork_revision") != context["fork_sha"]):
            raise ValueError("signed build or selected device identity differs")
        snapshot = Path(context["snapshot"])
        if snapshot.is_symlink() or not snapshot.resolve(strict=True).is_relative_to(run): raise ValueError("app snapshot is outside the owned run")
        before_snapshot = snapshot.stat()
        records = transcript.get("records")
        if (not isinstance(records, list) or not records or not isinstance(records[0], dict)
                or records[0].get("run_id") != run.name or type(records[0].get("pid")) is not int or records[0]["pid"] <= 0):
            raise ValueError("physical app run identity is invalid")
        pid = records[0]["pid"]
        if not isinstance(launch, dict) or launch.get("complete") is not True or launch.get("pid") != pid:
            raise ValueError("physical app launch differs from retained receipts")
        if capture.parse_completed_receipts(snapshot, run.name, pid) != records:
            raise ValueError("normalized app receipts differ from retained snapshot")
        capture.check_start_identity(records[0], signed)
        if (not isinstance(inspection, dict) or inspection.get("source") != "physical" or inspection.get("run_id") != run.name
                or inspection.get("pid") != pid or inspection.get("device") != bootstrap["device"].get("identifier")
                or inspection.get("end_sequence") != records[-1].get("sequence")
                or any(inspection.get(key) is not True for key in ("trace_complete", "process_complete", "crash_complete", "raw_joins_complete"))):
            raise ValueError("physical inspection identity or completeness differs")
        status_path = run / "device-inspections" / run.name / "coordinator-status.json"
        status_raw, status_id = qa._qa_read_owned(status_path); status = qa._qa_json(status_raw)
        if not isinstance(status, dict) or status.get("run_id") != run.name or status.get("complete") is not True:
            raise ValueError("pulled device inspection is incomplete")
        expected = {key:inspection[key] for key in ("run_id", "pid", "device", "end_sequence")}
        path, raw, receipt_id, fingerprints = postgate.verify_pulled_inspection(run, status.get("inspection"), expected, status.get("artifacts"), qa=qa)
        receipt = qa._qa_json(raw)
        if any(receipt.get(key) != inspection.get(key) for key in ("trace_complete", "process_complete", "crash_complete")):
            raise ValueError("pulled device inspection does not match coordinator inspection")
        memory, crash = transcript.get("memory"), transcript.get("crash_observations")
        if (not isinstance(memory, dict) or memory.get("source") != "physical" or memory.get("calibrated") is not True
                or not isinstance(memory.get("metric"), str) or not memory["metric"].strip() or memory["metric"].lower() == "synthetic"
                or not isinstance(memory.get("samples"), list)
                or any(not isinstance(item, dict) or item.get("source") != "physical" for item in memory["samples"])
                or not isinstance(crash, dict) or crash.get("source") != "physical" or crash.get("calibrated") is not True
                or any(crash.get(key) != "physical" for key in ("inventory_source", "process_source", "report_source"))
                or not isinstance(crash.get("processes"), list) or not isinstance(crash.get("reports"), list)
                or any(not isinstance(item, dict) or item.get("source") != "physical" for item in crash["processes"] + crash["reports"])):
            raise ValueError("physical memory, process or crash provenance is incomplete")
        if verify_calibrated_device_evidence(run, transcript, receipt, status["artifacts"]) is not True:
            raise ValueError("calibrated raw device evidence did not verify")
        candidate = reduce_candidate(transcript, helpers)
        after_snapshot = snapshot.stat()
        identity = lambda value:(value.st_dev, value.st_ino, value.st_mtime_ns, value.st_size)
        if (qa._qa_read_owned(path) != (raw, receipt_id) or qa._qa_read_owned(status_path) != (status_raw, status_id)
                or qa._qa_read_owned(run / "device-evidence/build/build-signed.json") != (signed_raw, signed_id)
                or qa._qa_read_owned(run / "bootstrap-status.json") != (bootstrap_raw, bootstrap_id)
                or qa._qa_read_owned(run / "manifest.json") != (manifest_raw, manifest_id)
                or qa._qa_read_owned(run / "device-evidence/launch-status.json") != (launch_raw, launch_id)
                or identity(before_snapshot) != identity(after_snapshot)
                or any(identity(path.lstat()) != fingerprint for path, fingerprint in fingerprints)):
            raise ValueError("physical source evidence changed during reduction")
        return candidate
    except Exception as error:
        raise EvidenceError(str(error)) from error


def reduce_candidate(transcript, helpers):
    """Reduce already-classified normalized evidence without assigning provenance."""
    EvidenceError = helpers.EvidenceError
    synthetic_memory, synthetic_crash = helpers.synthetic_memory, helpers.synthetic_crash
    observed_wire_ok, wire_continuous, json_text = helpers.observed_wire_ok, helpers.wire_continuous, helpers.json_text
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
    import importlib.util
    spec = importlib.util.spec_from_file_location("history_device_coordinator", __import__("pathlib").Path(__file__).with_name("history_device_coordinator.py"))
    coordinator = importlib.util.module_from_spec(spec); spec.loader.exec_module(coordinator)
    try:
        cores = coordinator.validate_core_evidence(transcript, spawned)
    except (ValueError, TypeError, KeyError) as error:
        raise EvidenceError(str(error)) from error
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


