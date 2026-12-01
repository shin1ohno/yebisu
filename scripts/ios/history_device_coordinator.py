"""Owned case manifest and evidence preparation helpers."""

import hashlib
import json
import os
from pathlib import Path
import re
from datetime import datetime, timezone


def app_manifest(allocation, validate_allocation):
    allocation = validate_allocation(allocation)
    return {"run_id": allocation["run_id"], "host": allocation["host"],
            "core_session": allocation["core_session"],
            "fixture_script": str(Path(allocation["host_run_dir"]) / "history-fixture.py"),
            "case": "primary", "panes": 4, "columns": 200, "emitted_rows": 60_000,
            "fixture_timeout": allocation["recorder_time_limit"] + allocation["post_gate_reserve"] + 60}


def matrix_cases(primary, validate_allocation):
    """Derive five distinct, owned case identities without launching a device."""
    primary = validate_allocation(primary)
    prefix = primary["run_id"][:48]
    digest = hashlib.sha256(primary["run_id"].encode("ascii")).hexdigest()[:8]
    cases = []
    for index, (panes, columns) in enumerate(((1, 120), (2, 120), (4, 120), (1, 200), (2, 200)), 1):
        run_id = f"{prefix}-{digest}-m{index}"
        allocation = dict(primary, run_id=run_id,
                          host_run_dir=str(Path(primary["host_run_dir"]).parent / run_id),
                          device_run_dir=str(Path(primary["device_run_dir"]).parent / run_id))
        manifest = app_manifest(allocation, validate_allocation)
        manifest.update(case="matrix", case_id=f"matrix-{panes}x{columns}", panes=panes, columns=columns)
        cases.append({"allocation":allocation, "manifest":validate_app_manifest(manifest)})
    return cases


def validate_app_manifest(manifest):
    """Validate the primary or matrix shape before a device launch is attempted."""
    fields = {"run_id", "host", "core_session", "fixture_script", "case", "panes", "columns", "emitted_rows", "fixture_timeout"}
    if not isinstance(manifest, dict) or set(manifest) not in (fields, fields | {"case_id"}):
        raise ValueError("invalid app manifest fields")
    if len(json.dumps(manifest, ensure_ascii=False).encode("utf-8")) > 8192:
        raise ValueError("app manifest is too large")
    for field in ("run_id", "host", "core_session", "fixture_script", "case"):
        text = manifest[field]
        if (not isinstance(text, str) or not text or len(text.encode("utf-8")) > 1024
                or any(ord(char) < 32 or 127 <= ord(char) <= 159 for char in text)):
            raise ValueError(f"invalid app manifest {field}")
    path = Path(manifest["fixture_script"])
    case_id = manifest.get("case_id", manifest["run_id"])
    primary = manifest["case"] == "primary" and manifest["panes"] == 4 and manifest["columns"] == 200
    matrix = (manifest["case"] == "matrix" and manifest["panes"] in (1, 2, 4)
              and manifest["columns"] in (120, 200) and (manifest["panes"], manifest["columns"]) != (4, 200))
    if (not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", manifest["run_id"])
            or not isinstance(case_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", case_id)
            or not path.is_absolute() or ".." in path.parts
            or type(manifest["panes"]) is not int or type(manifest["columns"]) is not int
            or not (primary or matrix)
            or type(manifest["emitted_rows"]) is not int or manifest["emitted_rows"] != 60_000
            or type(manifest["fixture_timeout"]) is not int or not 661 <= manifest["fixture_timeout"] <= 14_400):
        raise ValueError("invalid app manifest layout")
    return dict(manifest)


def prepare_matrix_case(primary_dir, previous_dir, case_dir, device, manifest, atomic_json):
    """Prepare fresh case evidence only after the previous owned app exited."""
    import shutil
    manifest = validate_app_manifest(manifest)
    if manifest["case"] != "matrix":
        raise ValueError("a matrix case manifest is required")
    primary, previous = (Path(path).resolve(strict=True) for path in (primary_dir, previous_dir))
    case = Path(case_dir)
    if (not case.is_absolute() or case.exists() or case.is_symlink()
            or case.name != manifest["run_id"] or case.parent.resolve(strict=True) != primary.parent
            or previous.parent != primary.parent or tuple(primary.parent.parts[-2:]) != ("target", "history-runs")):
        raise ValueError("matrix run paths do not share the owned device run root")
    for directory in (primary, previous):
        metadata = directory.stat()
        if metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
            raise ValueError("prior run directory must be owner-only")
    with (previous / "launch-status.json").open(encoding="utf-8") as stream:
        launch = json.load(stream)
    with (previous / "planned-end.json").open(encoding="utf-8") as stream:
        ended = json.load(stream)
    if (not isinstance(device, str) or not device or not isinstance(launch, dict) or not isinstance(ended, dict)
            or type(launch.get("pid")) is not int or launch["pid"] <= 0 or launch.get("complete") is not True
            or ended.get("pid") != launch["pid"] or ended.get("device") != device
            or ended.get("reason") != "post-inspection case transition"
            or ended.get("exit_observed") is not True or ended.get("complete") is not True):
        raise ValueError("previous owned process exit is not verified")
    inputs = ("install.json", "install-status.json", "device-selection.json", "build/build-signed.json")
    if (primary / "build").is_symlink():
        raise ValueError("primary build evidence directory cannot be a symlink")
    for name in inputs:
        source = primary / name
        if source.is_symlink() or not source.is_file():
            raise ValueError(f"primary install evidence is missing: {name}")
    case.mkdir(mode=0o700)
    try:
        for name in inputs:
            destination = case / name
            destination.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            with (primary / name).open("rb") as source, destination.open("xb") as output:
                shutil.copyfileobj(source, output, length=65536)
        atomic_json(case / "manifest.json", manifest)
        status = {"case_id":manifest.get("case_id", manifest["run_id"]), "run_id":manifest["run_id"],
                  "previous_run":previous.name, "previous_pid":launch["pid"], "phase":"prepared",
                  "physical_result":"pending", "complete":False}
        atomic_json(case / "case-status.json", status)
    except (OSError, ValueError) as error:
        raise ValueError(f"matrix case preparation failed; inspect {case}: {error}") from error
    return status


def input_qa_join(run_id, spawned, fixture, confirmations):
    """Join the two ordered host input bursts to the owned fixture and acknowledgements."""
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or not isinstance(spawned, dict) or spawned.get("kind") != "fixture-spawned"
            or spawned.get("run_id") != run_id or not isinstance(fixture, dict)
            or fixture.get("run_id") != run_id or fixture.get("phase") != "input-observed"
            or fixture.get("error") is not None or fixture.get("emitted") != 60_000):
        raise ValueError("input evidence does not belong to a completed owned fixture")
    ids, terminal = spawned.get("terminal_ids"), fixture.get("terminal")
    if (not isinstance(ids, list) or len(ids) < 2 or not isinstance(terminal, str)
            or any(not isinstance(item, str) or not item for item in ids)
            or terminal not in ids[:-1] or len(set(ids)) != len(ids)):
        raise ValueError("input fixture is not an owned target pane")
    observations = fixture.get("input_observations")
    if not isinstance(observations, list) or len(observations) != 2:
        raise ValueError("two ordered input observations are required")
    for item in observations:
        if (not isinstance(item, dict) or type(item.get("bytes")) is not int
                or not 1 <= item["bytes"] <= 4096 or not isinstance(item.get("sha256"), str)
                or not re.fullmatch(r"[0-9a-f]{64}", item["sha256"])
                or type(item.get("non_ascii")) is not bool):
            raise ValueError("invalid input observation")
    if observations[0]["non_ascii"] is not True:
        raise ValueError("Japanese input observation contains no non-ASCII text")
    if not isinstance(confirmations, dict):
        raise ValueError("physical confirmations must be explicit")
    keys = ("japanese", "hardware_keyboard", "candidate_cursor")
    if set(confirmations) != set(keys) or any(confirmations[key] is not None and type(confirmations[key]) is not bool for key in keys):
        raise ValueError("invalid physical confirmations")
    return {"run_id": run_id, "terminal": terminal, "input_observations": observations,
            "physical_results": {key: "pass" if confirmations[key] is True else
                                 "fail" if confirmations[key] is False else "pending" for key in keys}}


def matrix_qa_join(manifest, records, fixtures, wire_ok):
    """Join a completed matrix fill without manufacturing a physical result."""
    manifest = validate_app_manifest(manifest)
    if manifest["case"] != "matrix" or "case_id" not in manifest or not isinstance(records, list) or not isinstance(fixtures, list):
        raise ValueError("matrix manifest and observations are required")
    if any(not isinstance(row, dict) or row.get("run_id") != manifest["run_id"] for row in records):
        raise ValueError("matrix observation run mismatch")
    sequences = [row.get("sequence") for row in records]
    if any(type(value) is not int for value in sequences) or sequences != list(range(1, len(records) + 1)):
        raise ValueError("matrix receipt sequence is incomplete")
    spawned = [row for row in records if row.get("kind") == "fixture-spawned"]
    if len(spawned) != 1:
        raise ValueError("matrix fixture identity missing or duplicated")
    ids = spawned[0].get("terminal_ids")
    panes, columns = manifest["panes"], manifest["columns"]
    if (not isinstance(ids, list) or len(ids) != panes + 1
            or any(not isinstance(item, str) or not item for item in ids) or len(set(ids)) != len(ids)):
        raise ValueError("matrix pane identities are invalid")
    target = ids[:panes]
    connection = spawned[0].get("connection_id")
    if spawned[0].get("host") != manifest["host"]:
        raise ValueError("matrix host differs from allocation")
    if type(connection) is not int or connection <= 0:
        raise ValueError("matrix connection is missing")
    censuses = [row for row in records if row.get("kind") == "pane-census"]
    intervals = [row for row in records if row.get("kind") == "interval-complete"]
    endings = [row for row in records if row.get("kind") == "run-end"]
    if (len(censuses) != panes or len(intervals) != 1 or len(endings) != 1
            or len(fixtures) != panes or any(row.get("kind") == "tab-transition" for row in records)
            or intervals[0].get("return_index") != 0 or endings[0].get("completed_returns") != 0
            or not wire_ok(intervals[0], sorted(target), columns)
            or not all(spawned[0]["sequence"] < row["sequence"] < intervals[0]["sequence"] for row in censuses)
            or intervals[0]["sequence"] >= endings[0]["sequence"]):
        raise ValueError("matrix fill or transport evidence is incomplete")
    epoch = intervals[0].get("epoch")
    if type(epoch) is not int or epoch < 0 or any(row.get("epoch") != epoch for row in censuses + endings):
        raise ValueError("matrix attachment epoch changed")
    results = []
    for terminal in target:
        sample = [row for row in censuses if row.get("terminal_id") == terminal]
        fixture = [row for row in fixtures if isinstance(row, dict) and row.get("terminal") == terminal]
        if len(sample) != 1 or len(fixture) != 1:
            raise ValueError("matrix pane evidence missing or duplicated")
        row, host = sample[0], fixture[0]
        live = row.get("live_rows")
        if (row.get("connection_id") != connection or row.get("return_index") != 0
                or row.get("history_rows") != 50_000 or row.get("columns") != columns
                or type(live) is not int or not 0 < live <= 10_000
                or row.get("oldest_seen") != f"{terminal}:{60_000 - 50_000 - live:07d}"
                or row.get("newest_seen") != f"{terminal}:0059999"
                or row.get("contiguous") is not True or type(row.get("duplicates")) is not int or row["duplicates"] != 0
                or host.get("run_id") != manifest["run_id"] or host.get("phase") != "idle"
                or host.get("error") is not None or host.get("emitted") != 60_000
                or host.get("first") != 0 or host.get("last") != 59_999
                or host.get("columns") != columns or host.get("live_rows") != live):
            raise ValueError("matrix pane measurements disagree")
        results.append({"terminal": terminal, "columns": columns, "history_rows": 50_000,
                        "live_rows": live, "oldest_seen": row["oldest_seen"], "newest_seen": row["newest_seen"]})
    if any(row.get("connection_id") != connection for row in intervals + endings):
        raise ValueError("matrix connection changed")
    return {"run_id":manifest["run_id"], "case_id":manifest["case_id"], "panes":results,
            "memory_result":"pending", "physical_result":"pending"}


def scroll_qa_join(run_id, terminal, events, confirmation):
    """Join offset changes, a return to bottom and the owner's physical check."""
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or not isinstance(terminal, str) or not terminal or not isinstance(events, list)
            or len(events) < 3 or (confirmation is not None and type(confirmation) is not bool)):
        raise ValueError("invalid scroll evidence or confirmation")
    if any(not isinstance(row, dict) for row in events):
        raise ValueError("invalid scroll receipt")
    first = events[0]
    connection, epoch, tab = first.get("connection_id"), first.get("epoch"), first.get("tab_id")
    if type(connection) is not int or connection <= 0 or type(epoch) is not int or epoch < 0 or not isinstance(tab, str) or not tab:
        raise ValueError("scroll attachment identity missing")
    previous_sequence = 0
    offsets = []
    for row in events:
        seq, history, offset = row.get("sequence"), row.get("history_rows"), row.get("offset")
        if (row.get("kind") not in ("post-gate-visible", "post-gate-scroll") or row.get("run_id") != run_id
                or row.get("terminal_id") != terminal or row.get("connection_id") != connection
                or row.get("epoch") != epoch or row.get("tab_id") != tab
                or type(seq) is not int or seq <= previous_sequence or type(history) is not int or history <= 0
                or type(offset) is not int or not 0 <= offset <= history
                or type(row.get("live_rows")) is not int or row["live_rows"] <= 0):
            raise ValueError("scroll evidence identity, order or geometry mismatch")
        previous_sequence = seq
        offsets.append(offset)
    if offsets[0] != 0 or offsets[-1] != 0 or not any(offset > 0 for offset in offsets[1:-1]):
        raise ValueError("scroll and return to bottom are not observed")
    return {"run_id":run_id, "terminal":terminal, "offsets":offsets,
            "physical_result":"pass" if confirmation is True else "fail" if confirmation is False else "pending"}


def reconnect_gate_decision(run_id, gate, detach=None):
    """Only a validated, earlier gate receipt makes the reconnect step eligible."""
    if not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id):
        raise ValueError("invalid reconnect run identity")
    passed = (isinstance(gate, dict) and gate.get("run_id") == run_id
              and gate.get("validator_exit") == 0 and type(gate.get("validator_exit")) is int
              and gate.get("crash_complete") is True and gate.get("accepted") is True
              and type(gate.get("pid")) is int and gate["pid"] > 0 and isinstance(gate.get("launch_id"), str) and gate["launch_id"]
              and type(gate.get("last_sequence")) is int and gate["last_sequence"] > 0)
    if not passed:
        return {"prompt":False, "result":"not run"}
    if detach is None:
        return {"prompt":True, "result":"not run"}
    if (not isinstance(detach, dict) or detach.get("kind") != "qa-detach" or detach.get("run_id") != run_id
            or detach.get("pid") != gate["pid"] or detach.get("launch_id") != gate["launch_id"]
            or type(detach.get("sequence")) is not int or detach["sequence"] <= gate["last_sequence"]):
        return {"prompt":False, "result":"not run"}
    return {"prompt":False, "result":"eligible"}


def owned_fixture_cleanup_plan(manifest, listing, details):
    """Validate every labelled fixture before a caller touches any terminal."""
    manifest = validate_app_manifest(manifest)
    if not isinstance(listing, dict) or not isinstance(listing.get("terminals"), list) or not isinstance(details, list):
        raise ValueError("fixture inventory is missing")
    rows = listing["terminals"]
    if any(not isinstance(row, dict) or not isinstance(row.get("address"), str) for row in rows):
        raise ValueError("fixture inventory is malformed")
    addresses = [row["address"] for row in rows]
    if (len(addresses) != len(set(addresses)) or len(addresses) > manifest["panes"] + 1
            or any(not re.fullmatch(r"t[0-9a-z]+", address) for address in addresses)):
        raise ValueError("fixture inventory has foreign or duplicate terminals")
    if len(details) != len(addresses) or any(not isinstance(row, dict) for row in details):
        raise ValueError("fixture details are incomplete")
    by_address = {row.get("address"): row for row in details if isinstance(row.get("address"), str)}
    if len(by_address) != len(details) or set(by_address) != set(addresses):
        raise ValueError("fixture detail identities differ from inventory")
    by_index = set()
    plan = []
    for address in addresses:
        row = by_address[address]
        labels, argv, state = row.get("labels"), row.get("argv"), row.get("state")
        if (not isinstance(labels, dict) or labels.get("yebisu.history.run") != manifest["run_id"]
                or labels.get("yebisu.history.role") not in ("target", "parking") or not isinstance(argv, list)
                or state not in ("live", "finished")):
            raise ValueError("fixture labels, command or state are invalid")
        for index in range(manifest["panes"] + 1):
            receipt = str(Path(manifest["fixture_script"]).parent / f"fixture-{manifest['run_id']}-{index}.json")
            expected = ["python3", "-I", "-B", manifest["fixture_script"], "run", "--receipt", receipt,
                        "--run-id", manifest["run_id"], "--columns", str(manifest["columns"]),
                        "--rows", "60000", "--timeout", str(manifest["fixture_timeout"])]
            if index == manifest["panes"]:
                expected.append("--parking")
            if argv == expected and labels["yebisu.history.role"] == ("parking" if index == manifest["panes"] else "target"):
                break
        else:
            raise ValueError("fixture command differs from owned spawn")
        name = f"history-{manifest['run_id']}-{index}"
        listed = next(item for item in rows if item["address"] == address)
        if index in by_index or row.get("name") != name or listed.get("name") != name:
            raise ValueError("fixture name or spawn index is invalid")
        by_index.add(index)
        plan.append({"address":address, "name":name, "state":state, "index":index})
    return plan


def cleanup_owned_fixtures(manifest, core_probe, cli, sleep):
    """Inspect and clean one namespace, addressing only verified unique names."""
    manifest = validate_app_manifest(manifest)
    core_probe()
    label = f"yebisu.history.run={manifest['run_id']}"
    listing = cli(["ls", "--json", "--label", label])
    rows = listing.get("terminals") if isinstance(listing, dict) else None
    if not isinstance(rows, list) or any(not isinstance(row, dict) or not isinstance(row.get("name"), str) for row in rows):
        raise ValueError("owned fixture listing is invalid")
    names = [row["name"] for row in rows]
    allowed = {f"history-{manifest['run_id']}-{index}" for index in range(manifest["panes"] + 1)}
    if len(set(names)) != len(names) or any(name not in allowed for name in names):
        raise ValueError("fixture listing contains an unexpected name")
    details = [cli(["get", "--json", name]) for name in names]
    plan = owned_fixture_cleanup_plan(manifest, listing, details)
    cleaned = []
    for target in plan:
        name = target["name"]
        core_probe()
        current = cli(["get", "--json", name])
        owned_fixture_cleanup_plan(manifest, {"terminals":[{"address":target["address"], "name":name}]}, [current])
        if current["state"] == "live":
            core_probe()
            cli(["kill", "--json", name])
            for _ in range(20):
                current = cli(["get", "--json", name])
                owned_fixture_cleanup_plan(manifest, {"terminals":[{"address":target["address"], "name":name}]}, [current])
                if current["state"] == "finished":
                    break
                sleep(0.25)
            else:
                raise ValueError("owned fixture did not finish within 20 bounded probes")
        core_probe()
        cli(["rm", "--json", name])
        cleaned.append(name)
    core_probe()
    remaining = cli(["ls", "--json", "--label", label])
    if not isinstance(remaining, dict) or remaining.get("terminals") != []:
        raise ValueError("owned fixture inventory is not empty after cleanup")
    return cleaned


# Executed as literal Python argv on the allocated host; never uses a shell.
HOST_HC_COMMAND = r'''
import os,socket,stat,subprocess,sys
from pathlib import Path
root,runtime,state,sock=map(Path,sys.argv[1:5]);session=sys.argv[5];args=sys.argv[6:]
for path in (root,runtime,state,sock.parent):
    if not path.resolve(strict=True).is_relative_to(root.resolve(strict=True)): raise ValueError("namespace escapes root")
    cursor=root
    for component in (None,*path.relative_to(root).parts):
        if component is not None: cursor=cursor/component
        meta=cursor.lstat()
        if stat.S_ISLNK(meta.st_mode) or not stat.S_ISDIR(meta.st_mode) or meta.st_uid!=os.getuid() or meta.st_mode&0o077: raise ValueError("namespace is not owner-only")
if sock != runtime/"herdr-core"/(session+".sock") or sock.is_symlink(): raise ValueError("invalid core socket")
meta=sock.lstat()
if not stat.S_ISSOCK(meta.st_mode) or meta.st_uid!=os.getuid(): raise ValueError("invalid socket owner")
client=socket.socket(socket.AF_UNIX)
try:
    os.chdir(sock.parent);client.settimeout(2);client.connect(sock.name)
finally:client.close()
env={key:value for key,value in os.environ.items() if not key.startswith(("HC_","HERDR_"))}
env.update(HC_SESSION=session,XDG_RUNTIME_DIR=str(runtime),XDG_STATE_HOME=str(state))
result=subprocess.run(["hc",*args],env=env,capture_output=True,text=True,timeout=30,check=False)
sys.stdout.write(result.stdout);sys.stderr.write(result.stderr);sys.exit(result.returncode)
'''


def reconnect_qa_join(gate, spawned, records, fixtures, cleanup, wire_ok, wire_continuous):
    """Join post-PASS detach, same-fixture replay and verified host cleanup."""
    if not isinstance(spawned, dict) or spawned.get("kind") != "fixture-spawned":
        raise ValueError("reconnect fixture spawn is missing")
    run_id, pid, launch = spawned.get("run_id"), spawned.get("pid"), spawned.get("launch_id")
    if (not isinstance(run_id, str) or type(pid) is not int or pid <= 0 or not isinstance(launch, str) or not launch
            or not isinstance(records, list) or any(not isinstance(row, dict) for row in records)):
        raise ValueError("reconnect run identity is invalid")
    detach = [row for row in records if row.get("kind") == "qa-detach"]
    if len(detach) != 1 or reconnect_gate_decision(run_id, gate, detach[0])["result"] != "eligible":
        return {"run_id":run_id, "result":"not run", "physical_result":"pending"}
    sequences = [row.get("sequence") for row in records]
    if (any(type(value) is not int for value in sequences) or any(a >= b for a, b in zip(sequences, sequences[1:]))
            or any(row.get("run_id") != run_id or row.get("pid") != pid or row.get("launch_id") != launch for row in records)):
        raise ValueError("reconnect receipt order or process identity changed")
    ids = spawned.get("terminal_ids")
    if (not isinstance(ids, list) or len(ids) != 5 or any(not isinstance(value, str) or not value for value in ids)
            or len(set(ids)) != 5 or not isinstance(fixtures, list) or len(fixtures) != 4):
        raise ValueError("reconnect terminal or host fixture identities are invalid")
    target = sorted(ids[:4])
    def exactly(kind):
        rows = [row for row in records if row.get("kind") == kind]
        if len(rows) != 1:
            raise ValueError(f"{kind} receipt missing or duplicated")
        return rows[0]
    start, initial = exactly("reconnect-start"), exactly("reconnect-initial-replay")
    interval, end = exactly("reconnect-interval-complete"), exactly("reconnect-end")
    census = [row for row in records if row.get("kind") == "reconnect-pane-census"]
    connection, epoch = start.get("connection_id"), initial.get("epoch")
    if (type(connection) is not int or connection <= 0 or connection == spawned.get("connection_id")
            or start.get("host") != spawned.get("host") or start.get("core_id") != spawned.get("core_id")
            or type(epoch) is not int or epoch < 0 or end.get("completed_returns") != 1 or len(census) != 4
            or not detach[0]["sequence"] < start["sequence"] < initial["sequence"] < interval["sequence"] < end["sequence"]
            or any(not initial["sequence"] < row["sequence"] < interval["sequence"] for row in census)
            or any(row.get("connection_id") != connection or row.get("epoch") != epoch for row in [initial, interval, end] + census)
            or not wire_ok(initial, target) or not wire_ok(interval, target) or not wire_continuous([initial, interval])):
        raise ValueError("reconnect transition or transport evidence is incomplete")
    for terminal in target:
        observed = [row for row in census if row.get("terminal_id") == terminal]
        host = [row for row in fixtures if isinstance(row, dict) and row.get("terminal") == terminal]
        if len(observed) != 1 or len(host) != 1:
            raise ValueError("reconnect pane evidence missing or duplicated")
        row, fixture = observed[0], host[0]
        if fixture.get("phase") == "failed":
            raise ValueError(f"post-gate fixture failed: {fixture.get('error') or 'unknown failure'}")
        live = row.get("live_rows")
        if (type(live) is not int or not 0 < live <= 10_000 or row.get("columns") != 200
                or row.get("history_rows") != 10_000 or row.get("return_index") != 1
                or row.get("oldest_seen") != f"{terminal}:{60_000 - 10_000 - live:07d}"
                or row.get("newest_seen") != f"{terminal}:0059999" or row.get("contiguous") is not True
                or type(row.get("duplicates")) is not int or row["duplicates"] != 0
                or fixture.get("run_id") != run_id or fixture.get("emitted") != 60_000
                or fixture.get("columns") != 200 or fixture.get("live_rows") != live or fixture.get("error") is not None
                or fixture.get("phase") not in ("idle", "input-observed", "editor-stopped")):
            raise ValueError("reconnect replay or host fixture evidence disagrees")
    if not isinstance(cleanup, dict) or cleanup.get("run_id") != run_id or cleanup.get("complete") is not True:
        raise ValueError("owned fixture cleanup is incomplete")
    return {"run_id":run_id, "result":"complete", "physical_result":"pending", "terminal_ids":target}


def record_reconnect_qa(run_dir, gate, spawned, records, fixtures, cleanup, wire_ok, wire_continuous, atomic_json):
    """Write a durable incomplete status if post-gate evidence cannot be joined."""
    from datetime import datetime, timezone
    run = Path(run_dir).resolve(strict=True)
    receipt = run / "reconnect-qa.json"
    if receipt.exists():
        raise ValueError("reconnect QA receipt already exists")
    try:
        result = reconnect_qa_join(gate, spawned, records, fixtures, cleanup, wire_ok, wire_continuous)
    except (OSError, ValueError, KeyError, TypeError) as error:
        result = {"run_id":spawned.get("run_id") if isinstance(spawned, dict) else None, "result":"incomplete", "physical_result":"pending", "error":str(error)}
        status_path = run / "run-status.json"
        with status_path.open(encoding="utf-8") as stream:
            status = json.load(stream)
        status.update(phase="incomplete", failure=str(error),
                      owner_action="wait for the controller to inspect post-gate QA",
                      updated_at=datetime.now(timezone.utc).isoformat())
        atomic_json(status_path, status)
    atomic_json(receipt, result)
    return result


def gate_owner_status(state, progress, readiness, updated_at):
    """Issue each return prompt only after the prior observed interval completed."""
    if not isinstance(state, dict) or not isinstance(progress, dict):
        raise ValueError("gate status inputs are invalid")
    count, prompted = progress.get("returns"), state.get("prompted_return", 0)
    if (type(count) is not int or not 0 <= count <= 20 or type(prompted) is not int
            or not 0 <= prompted <= 20 or type(progress.get("fill_complete")) is not bool):
        raise ValueError("gate progress or prior prompt is invalid")
    if count < state.get("returns", 0) or count > prompted:
        raise ValueError("return occurred without its prior owner prompt")
    result = dict(state, pane_counts=progress["pane_counts"], returns=count, updated_at=updated_at)
    if not isinstance(readiness, dict) or any(readiness.get(key) is not True for key in ("ready", "calibrated", "physical_ready", "recorder_live", "preconnect_authorized")):
        result["owner_action"] = "wait for the controller to verify memory and the retained receipts"
    elif not progress["fill_complete"]:
        result.update(phase="filling", owner_action=("wait for the fill" if progress.get("fixture_spawned") is True
                                                    else "connect the allocated target once and wait for the fill"))
    elif count < 20:
        result.update(phase="returning", prompted_return=count + 1,
                      owner_action=f"return {count + 1}/20: select parking, then target; wait for completion")
    else:
        result.update(phase="collecting", owner_action="wait for trace and crash evidence inspection")
    return result



def probe_gate_recorder(run, destination, allocation, readiness, capture, *, process=None):
    """Require the owned local process or identity-matched remote recorder to be live."""
    if not isinstance(readiness, dict) or any(readiness.get(key) is not True for key in ("ready", "calibrated", "physical_ready")):
        return readiness
    import json
    run, destination = Path(run), Path(destination)
    start = json.loads((run / "main-recorder-start.json").read_text(encoding="utf-8"))
    address = start.get("address")
    if (start.get("complete") is not True or type(start.get("pid")) is not int or start["pid"] <= 0
            or not isinstance(start.get("argv"), list) or not start["argv"]): raise ValueError("recorder identity is unavailable")
    if address is None:
        if (allocation.get("device_exec_prefix") != [] or process is None or process.pid != start["pid"]
                or process.args != start["argv"] or process.poll() is not None
                or type(start.get("local_created_ns")) is not int or start["local_created_ns"] <= 0
                or start["local_created_ns"] != readiness.get("recorder_created_ns")):
            raise ValueError("owned local recorder is not live with the registered identity")
        capture.atomic_json(destination / "recorder-live.json", {"pid":process.pid, "argv":process.args,
                                                                  "state":"live", "created_ns":start["local_created_ns"]})
    else:
        if not isinstance(address, str) or not address or allocation.get("device_status_prefix") != ["hc", "get", "--json"]:
            raise ValueError("verified remote recorder identity is unavailable")
        detail = json.loads(capture.run_literal(allocation["device_status_prefix"], [address], destination / "recorder-live.json", timeout=10))
        if (not isinstance(detail, dict) or detail.get("address") != address or detail.get("pid") != start.get("pid")
                or detail.get("argv") != start.get("argv") or detail.get("state") != "live"
                or type(detail.get("created_ms")) is not int or detail["created_ms"] * 1_000_000 != readiness.get("recorder_created_ns")):
            raise ValueError("owned recorder is not live with the registered identity")
    result = dict(readiness, recorder_live=True, preconnect_authorized=False)
    if (run / "connect-prompt.json").exists():
        validate_connect_prompt(run, allocation.get("expected_host_core"))
        result["preconnect_authorized"] = True
    return result


def drive_primary_snapshots(run_dir, run_id, pid, time_limit, snapshot, process_check, advance_fill, capture, atomic_json,
                            *, monotonic, sleep):
    """Collect until the flushed primary end, without declaring device acceptance."""
    from datetime import datetime, timezone
    import json
    run = Path(run_dir).resolve(strict=True)
    if (not isinstance(run_id, str) or not run_id or type(pid) is not int or pid <= 0
            or type(time_limit) is not int or not 1 <= time_limit <= 7200):
        raise ValueError("invalid primary snapshot allocation")
    status_path = run / "run-status.json"
    index, fill_started = 1, False
    try:
        import math
        start = json.loads((run / "main-recorder-start.json").read_text(encoding="utf-8"))
        readiness = json.loads((run / "main-recorder-readiness.json").read_text(encoding="utf-8"))
        begun = start.get("monotonic_start") if isinstance(start, dict) else None
        if (not isinstance(readiness, dict) or any(readiness.get(key) is not True for key in ("ready", "calibrated", "physical_ready"))
                or not isinstance(start, dict) or start.get("complete") is not True
                or type(start.get("pid")) is not int or start["pid"] <= 0
                or start.get("limit_seconds") != time_limit or isinstance(begun, bool)
                or not isinstance(begun, (int, float)) or not math.isfinite(begun) or begun > monotonic()):
            raise ValueError("calibrated owned recorder readiness is required")
        deadline = begun + time_limit
        while monotonic() < deadline and index <= 999999:
            observed = process_check(index)
            if (not isinstance(observed, dict) or observed.get("calibrated") is not True
                    or type(observed.get("pid")) is not int or observed["pid"] != pid or observed.get("running") is not True):
                raise ValueError("owned app process is not verified live")
            if monotonic() >= deadline:
                raise ValueError("process probe exceeded the recording window")
            outcome = snapshot(index)
            if monotonic() >= deadline:
                raise ValueError("snapshot exceeded the recording window")
            if (not isinstance(outcome, dict) or outcome.get("complete") is not True
                    or type(outcome.get("index")) is not int or outcome["index"] != index):
                raise ValueError("snapshot did not complete")
            path = run / "snapshots" / f"{index:06d}" / "history.jsonl"
            records = capture.parse_receipt_prefix(path, run_id, pid)
            if outcome.get("last_sequence") != records[-1]["sequence"]:
                raise ValueError("snapshot sequence differs from copied receipt")
            if not fill_started:
                phase = advance_fill(records)
                if monotonic() >= deadline:
                    raise ValueError("fixture setup exceeded the recording window")
                if phase not in ("waiting-attachments", "waiting-fixtures", "initializing", "waiting-ready", "filling"):
                    raise ValueError("fixture setup returned an invalid phase")
                fill_started = phase == "filling"
                if not fill_started and any(row.get("kind") == "pane-census" for row in records):
                    raise ValueError("census preceded verified fixture fill")
            state = json.loads(status_path.read_text(encoding="utf-8"))
            ended = [row for row in records if row.get("kind") == "run-end"]
            if ended:
                if (len(ended) != 1 or records[-1] != ended[0] or ended[0].get("completed_returns") != 20
                        or state.get("returns") != 20):
                    raise ValueError("primary end lacks 20 observed returns")
                state.update(phase="collecting", owner_action="wait for trace and crash evidence inspection",
                             updated_at=datetime.now(timezone.utc).isoformat(), failure=None)
                atomic_json(status_path, state)
                return {"complete":True, "physical_accepted":False, "last_sequence":records[-1]["sequence"]}
            index += 1
            sleep(min(1, max(0, deadline - monotonic())))
        raise ValueError("primary snapshots exceeded the bounded recording window")
    except BaseException as error:
        try:
            state = json.loads(status_path.read_text(encoding="utf-8"))
            state.update(phase="incomplete", failure=str(error) or type(error).__name__,
                         owner_action="wait for the controller to inspect the retained evidence",
                         updated_at=datetime.now(timezone.utc).isoformat())
            atomic_json(status_path, state)
        except (OSError, ValueError, TypeError):
            pass
        if not isinstance(error, Exception):
            raise
        raise ValueError(f"primary snapshot collection incomplete: {error}") from error


def advance_fixture_fill(run_dir, manifest, records, host_receipts, core_before, core_first, elapsed_ms,
                         bundle, capture, runner):
    """Advance only an owned fixture with all blank attachments and PTY receipts."""
    import json
    run = Path(run_dir)
    panes = manifest.get("panes")
    if type(panes) is not int or panes <= 0 or not isinstance(records, list):
        raise ValueError("invalid fixture advancement inputs")
    spawned = [row for row in records if isinstance(row, dict) and row.get("kind") == "fixture-spawned"]
    attachments = [row for row in records if isinstance(row, dict) and row.get("kind") == "attachment-ready"]
    replay = [row for row in records if isinstance(row, dict) and row.get("kind") == "initial-replay"]
    if len(spawned) > 1 or len(attachments) > panes or len(replay) > 1:
        raise ValueError("fixture attachment evidence is ambiguous")
    if not spawned or len(attachments) < panes or not replay:
        return "waiting-attachments"
    import time
    expected = {key:core_first.get(key) for key in ("core_id", "pid", "holder_instance")} if isinstance(core_first, dict) else {}
    join_path = run / "core-hello-join.json"
    if not join_path.exists():
        join_app_hello(run, spawned[0], expected, time.monotonic_ns() // 1_000_000, capture.atomic_json)
    require_app_hello_join(run, spawned[0], expected)
    if not isinstance(host_receipts, list) or len(host_receipts) < panes:
        return "waiting-fixtures"
    if len(host_receipts) != panes:
        raise ValueError("fixture receipt count is ambiguous")
    init_path, fill_path = run / "init-status.json", run / "fill-status.json"
    if not init_path.exists():
        bundle.send_controls(run, manifest, spawned[0], attachments, host_receipts, core_before, core_first,
                             elapsed_ms, capture, runner, phase="init")
        return "initializing"
    init = json.loads(init_path.read_text(encoding="utf-8"))
    if not isinstance(init, dict) or init.get("complete") is not True or len(init.get("sent", [])) != panes:
        raise ValueError("fixture initialization was incomplete")
    if fill_path.exists():
        fill = json.loads(fill_path.read_text(encoding="utf-8"))
        if not isinstance(fill, dict) or fill.get("complete") is not True or len(fill.get("sent", [])) != panes:
            raise ValueError("fixture fill was incomplete")
        return "filling"
    if any(not isinstance(item, dict) for item in host_receipts):
        raise ValueError("fixture receipt is invalid")
    if any(item.get("phase") == "waiting" for item in host_receipts):
        return "waiting-ready"
    bundle.send_fill_controls(run, manifest, spawned[0], attachments, host_receipts, core_before, core_first,
                              elapsed_ms, capture, runner, replay[0])
    return "filling"


HOST_FIXTURE_READ = r'''
import json,os,stat,sys
from pathlib import Path
root=Path(sys.argv[1]);run_id=sys.argv[2];count=int(sys.argv[3])
meta=root.lstat()
if root.is_symlink() or not stat.S_ISDIR(meta.st_mode) or meta.st_uid!=os.getuid() or meta.st_mode&0o077:
    raise ValueError("fixture directory is not owner-only")
rows=[]
for index in range(count):
    path=root/f"fixture-{run_id}-{index}.json"
    try: fd=os.open(path,os.O_RDONLY | os.O_NOFOLLOW)
    except FileNotFoundError: continue
    with os.fdopen(fd,"r",encoding="utf-8") as stream:
        info=os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode&0o077 or info.st_size>65536:
            raise ValueError("fixture receipt is not an owner-only regular file")
        item=json.load(stream)
        if not isinstance(item,dict) or item.get("run_id")!=run_id:
            raise ValueError("fixture receipt run identity differs")
        rows.append(item)
print(json.dumps(rows,sort_keys=True))
'''


def read_host_fixtures(allocation, manifest, destination, capture, runner):
    """Retain the current small, owner-only PTY receipts over literal argv."""
    run_id, panes = manifest.get("run_id"), manifest.get("panes")
    root = Path(allocation.get("host_run_dir", ""))
    script = Path(manifest.get("fixture_script", ""))
    if (not isinstance(run_id, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", run_id)
            or type(panes) is not int or panes not in (1, 2, 4) or not root.is_absolute()
            or ".." in root.parts or root.name != run_id or script != root / "history-fixture.py"):
        raise ValueError("fixture receipt paths or run identity are invalid")
    output = capture.run_literal(allocation["host_exec_prefix"], ["python3", "-I", "-B", "-c", HOST_FIXTURE_READ,
                                 str(root), run_id, str(panes)], Path(destination), runner=runner, timeout=10)
    rows = json.loads(output)
    if not isinstance(rows, list) or len(rows) > panes:
        raise ValueError("host fixture receipt collection is invalid")
    return rows


def preconnect_identity(preflight, before, expected, prompt_ms):
    """Check the controller identity and two unmodified pre-connect observations."""
    fields = ("core_id", "pid", "holder_instance")
    if not all(isinstance(item, dict) for item in (preflight, before, expected)) or type(prompt_ms) is not int:
        raise ValueError("pre-connect core evidence is missing")
    first, second = preflight.get("identity"), before.get("identity")
    if (preflight.get("phase") != "preflight" or before.get("phase") != "before-attach"
            or preflight.get("complete") is not True or before.get("complete") is not True
            or preflight.get("hello_verified") is not False or before.get("hello_verified") is not False
            or not isinstance(first, dict) or not isinstance(second, dict)
            or not isinstance(first.get("core_id"), str) or not first["core_id"]
            or not isinstance(first.get("holder_instance"), str) or not first["holder_instance"]
            or type(first.get("pid")) is not int or first["pid"] <= 0
            or any(first.get(key) is None or first.get(key) != second.get(key) or first.get(key) != expected.get(key) for key in fields)):
        raise ValueError("pre-connect sample differs from the allocated core")
    times = [preflight.get("monotonic_start_ms"), preflight.get("monotonic_end_ms"),
             before.get("monotonic_start_ms"), before.get("monotonic_end_ms"), prompt_ms]
    if any(type(value) is not int or value < 0 for value in times) or times != sorted(times) or times[3] >= times[4]:
        raise ValueError("before-attach observation was not completed before the connect prompt")
    if (type(first.get("uptime_ms")) is not int or type(second.get("uptime_ms")) is not int
            or second["uptime_ms"] < max(first["uptime_ms"], times[2] - times[0])):
        raise ValueError("allocated core continuity before connection is invalid")
    return {key:first[key] for key in fields}


def prepare_connect_prompt(run_dir, run_id, expected, readiness, issued_ms, atomic_json):
    """Bind the actual pre-connect sample bytes before exposing the connect action."""
    run = Path(run_dir).resolve(strict=True)
    prompt = run / "connect-prompt.json"
    if prompt.exists() or not isinstance(run_id, str) or run.name != run_id:
        raise ValueError("connect prompt is reused or has the wrong run identity")
    if not isinstance(readiness, dict) or any(readiness.get(key) is not True for key in ("ready", "calibrated", "physical_ready", "recorder_live")):
        raise ValueError("connect prompt requires a calibrated live recorder")
    first = json.loads((run / "core-status-preflight-receipt.json").read_text(encoding="utf-8"))
    raw = (run / "core-status-before-attach-receipt.json").read_bytes()
    before = json.loads(raw)
    identity = preconnect_identity(first, before, expected, issued_ms)
    result = {"run_id":run_id, "issued_mono_ms":issued_ms, "before_sha256":hashlib.sha256(raw).hexdigest(),
              "expected_host_core":identity, "connect_authorized":True}
    atomic_json(prompt, result)
    return result


def validate_connect_prompt(run, expected):
    prompt = json.loads((run / "connect-prompt.json").read_text(encoding="utf-8"))
    first = json.loads((run / "core-status-preflight-receipt.json").read_text(encoding="utf-8"))
    raw = (run / "core-status-before-attach-receipt.json").read_bytes()
    before = json.loads(raw)
    if (not isinstance(prompt, dict) or prompt.get("run_id") != run.name or prompt.get("connect_authorized") is not True
            or prompt.get("before_sha256") != hashlib.sha256(raw).hexdigest()):
        raise ValueError("pre-connect observation was rewritten or prompt is invalid")
    identity = preconnect_identity(first, before, expected, prompt.get("issued_mono_ms"))
    if prompt.get("expected_host_core") != identity:
        raise ValueError("connect prompt does not match the allocated core")
    return prompt, before


def join_app_hello(run_dir, spawned, expected, joined_ms, atomic_json):
    """Join the actual app hello without changing the earlier observation."""
    run = Path(run_dir).resolve(strict=True)
    path = run / "core-hello-join.json"
    if path.exists(): raise ValueError("app hello join is already recorded")
    prompt, before = validate_connect_prompt(run, expected)
    if (not isinstance(spawned, dict) or spawned.get("kind") != "fixture-spawned"
            or spawned.get("run_id") != run.name or type(spawned.get("sequence")) is not int
            or spawned["sequence"] <= 0 or spawned.get("core_id") != before["identity"]["core_id"]
            or type(joined_ms) is not int or joined_ms < prompt["issued_mono_ms"]):
        raise ValueError("app hello does not match the pre-connect core sample")
    result = {"run_id":run.name, "core_id":spawned["core_id"], "spawn_sequence":spawned["sequence"],
              "before_sha256":prompt["before_sha256"], "joined_mono_ms":joined_ms, "verified":True}
    atomic_json(path, result)
    return result


def validate_core_evidence(transcript, spawned):
    """Join immutable pre-connect bytes, the real app hello, and later core samples."""
    cores = transcript.get("core_samples")
    phases = ("preflight", "before-attach", "after-fill", "after-returns")
    expected, prompt, join = (transcript.get(name) for name in ("expected_host_core", "connect_prompt", "core_hello_join"))
    raw = transcript.get("core_before_raw")
    if (not isinstance(cores, list) or len(cores) != len(phases) or not isinstance(raw, str)
            or not isinstance(prompt, dict) or not isinstance(join, dict) or not isinstance(expected, dict)):
        raise ValueError("pre-connect core evidence or hello join is missing")
    raw_bytes = raw.encode("utf-8")
    if len(raw_bytes) > 65536 or json.loads(raw) != cores[1]:
        raise ValueError("pre-connect observation was rewritten")
    identity = preconnect_identity(cores[0], cores[1], expected, prompt.get("issued_mono_ms"))
    digest = hashlib.sha256(raw_bytes).hexdigest()
    if (prompt.get("run_id") != spawned.get("run_id") or prompt.get("connect_authorized") is not True
            or prompt.get("before_sha256") != digest or prompt.get("expected_host_core") != identity
            or join.get("verified") is not True or join.get("run_id") != spawned.get("run_id")
            or join.get("core_id") != spawned.get("core_id") or join.get("core_id") != identity["core_id"]
            or join.get("spawn_sequence") != spawned.get("sequence") or join.get("before_sha256") != digest
            or type(join.get("joined_mono_ms")) is not int or join["joined_mono_ms"] < prompt["issued_mono_ms"]
            or not isinstance(cores[2], dict) or type(cores[2].get("monotonic_start_ms")) is not int
            or join["joined_mono_ms"] > cores[2]["monotonic_start_ms"]):
        raise ValueError("app hello join or pre-connect sample binding is invalid")
    previous, previous_time = None, None
    for phase, receipt in zip(phases, cores, strict=True):
        if (not isinstance(receipt, dict) or receipt.get("phase") != phase or receipt.get("complete") is not True
                or type(receipt.get("monotonic_start_ms")) is not int or type(receipt.get("monotonic_end_ms")) is not int
                or receipt["monotonic_start_ms"] < 0 or receipt["monotonic_end_ms"] < receipt["monotonic_start_ms"]):
            raise ValueError("core status receipt invalid")
        core = receipt.get("identity")
        if (not isinstance(core, dict) or core.get("core_id") != spawned.get("core_id")
                or type(core.get("pid")) is not int or core["pid"] <= 0
                or not isinstance(core.get("holder_instance"), str) or not core["holder_instance"]
                or type(core.get("uptime_ms")) is not int or core["uptime_ms"] < 0
                or type(core.get("started_ms")) is not int or core["started_ms"] < 0
                or (phase in ("after-fill", "after-returns") and receipt.get("hello_verified") is not True)):
            raise ValueError("core boot observation invalid")
        midpoint = (receipt["monotonic_start_ms"] + receipt["monotonic_end_ms"]) // 2
        if previous and (any(core[key] != previous[key] for key in ("core_id", "pid", "holder_instance"))
                         or midpoint < previous_time or core["uptime_ms"] < midpoint - previous_time
                         or core["uptime_ms"] < previous["uptime_ms"]
                         or abs(core["started_ms"] - previous["started_ms"]) > 1000):
            raise ValueError("core boot changed")
        previous, previous_time = core, midpoint
    return cores



def require_app_hello_join(run, spawned, expected):
    prompt, before = validate_connect_prompt(Path(run), expected)
    join = json.loads((Path(run) / "core-hello-join.json").read_text(encoding="utf-8"))
    if (not isinstance(join, dict) or join.get("verified") is not True or join.get("run_id") != Path(run).name
            or spawned.get("run_id") != Path(run).name or join.get("core_id") != before["identity"]["core_id"]
            or join.get("core_id") != spawned.get("core_id") or join.get("spawn_sequence") != spawned.get("sequence")
            or join.get("before_sha256") != prompt["before_sha256"]
            or type(join.get("joined_mono_ms")) is not int or join["joined_mono_ms"] < prompt["issued_mono_ms"]):
        raise ValueError("recorded app hello join is inconsistent")
    return join


REMOTE_PROCESS_SAMPLE = r'''
import importlib.util,json,sys
spec=importlib.util.spec_from_file_location("history_device_capture",sys.argv[1])
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
result=module.collect_process_sample(sys.argv[2],sys.argv[3],int(sys.argv[4]),int(sys.argv[5]))
print(json.dumps(result,sort_keys=True))
'''


def collect_owned_process_sample(run_dir, allocation, device, pid, index, capture):
    """Retain matching device-side process output and command receipt on the host."""
    run = Path(run_dir).resolve(strict=True)
    remote = Path(allocation.get("device_run_dir", ""))
    run_id = allocation.get("run_id")
    if (not remote.is_absolute() or ".." in remote.parts or remote.name != run_id
            or tuple(remote.parts[-3:]) != ("target", "history-runs", run_id)
            or not isinstance(device, str) or not device or type(pid) is not int or pid <= 0
            or type(index) is not int or not 1 <= index <= 999999):
        raise ValueError("process monitor allocation is invalid")
    parent = run / "process-monitor"
    parent.mkdir(mode=0o700, exist_ok=True)
    metadata = parent.lstat()
    if parent.is_symlink() or metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        raise ValueError("process monitor directory is not owner-only")
    destination = parent / f"{index:06d}"
    destination.mkdir(mode=0o700)
    module = remote.parents[2] / "scripts/ios/history_device_capture.py"
    output = capture.run_literal(allocation["device_exec_prefix"], ["python3", "-I", "-B", "-c", REMOTE_PROCESS_SAMPLE,
                                 str(module), str(remote), device, str(pid), str(index)], destination / "command.json", timeout=120)
    returned = json.loads(output)
    for suffix, local in (("", "processes.json"), ("-status", "status.json")):
        name = f"processes-monitor-{index:06d}{suffix}.json"
        capture.pull_text(run, remote / name, destination / local, allocation["device_machine"], allocation["device_exec_prefix"])
    retained = json.loads((destination / "status.json").read_text(encoding="utf-8"))
    if (not isinstance(returned, dict) or retained != returned or retained.get("index") != index
            or retained.get("pid") != pid or retained.get("device") != device
            or retained.get("capture_complete") is not True or retained.get("calibrated") is not False
            or retained.get("running") is not None):
        raise ValueError("retained uncalibrated process sample does not match command output")
    return retained


REMOTE_CRASH_INVENTORY = r'''
import importlib.util,json,sys
spec=importlib.util.spec_from_file_location("history_device_capture",sys.argv[1])
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
print(json.dumps(module.collect_crash_inventory(sys.argv[2],sys.argv[3],sys.argv[4]),sort_keys=True))
'''


def collect_owned_crash_inventory(run_dir, allocation, device, pid, phase, snapshot, capture, *, expected_returns=20):
    """Retain post-end inventory output; never infer report absence from listing success."""
    run = Path(run_dir).resolve(strict=True)
    remote, run_id = Path(allocation.get("device_run_dir", "")), allocation.get("run_id")
    sample = Path(snapshot)
    if (not remote.is_absolute() or ".." in remote.parts or remote.name != run_id
            or tuple(remote.parts[-3:]) != ("target", "history-runs", run_id)
            or not isinstance(device, str) or not device or type(pid) is not int or pid <= 0
            or phase not in ("after", "final") or type(expected_returns) is not int or expected_returns not in (0, 20)
            or sample.is_symlink() or not sample.is_file()
            or not sample.resolve().is_relative_to(run)):
        raise ValueError("crash inventory allocation is invalid")
    launch = json.loads((run / "device-evidence/launch-status.json").read_text(encoding="utf-8"))
    if launch.get("complete") is not True or launch.get("pid") != pid:
        raise ValueError("crash inventory lacks the owned app launch")
    if expected_returns == 20:
        capture.parse_completed_receipts(sample, run_id, pid)
    else:
        records = capture.parse_receipt_prefix(sample, run_id, pid)
        endings = [row for row in records if row.get("kind") == "run-end"]
        if len(endings) != 1 or endings[0].get("completed_returns") != 0:
            raise ValueError("unique completed matrix end is missing")
    parent = run / "crash-inventories"
    parent.mkdir(mode=0o700, exist_ok=True)
    metadata = parent.lstat()
    if parent.is_symlink() or metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        raise ValueError("crash inventory directory is not owner-only")
    previous = None
    if phase == "final":
        previous = json.loads((parent / "after/status.json").read_text(encoding="utf-8"))
        if (not isinstance(previous, dict) or previous.get("phase") != "after" or previous.get("capture_complete") is not True
                or previous.get("device") != device or type(previous.get("monotonic_end_ns")) is not int):
            raise ValueError("final crash inventory lacks the previous inventory")
    destination = parent / phase
    destination.mkdir(mode=0o700)
    module = remote.parents[2] / "scripts/ios/history_device_capture.py"
    output = capture.run_literal(allocation["device_exec_prefix"], ["python3", "-I", "-B", "-c", REMOTE_CRASH_INVENTORY,
                                 str(module), str(remote), device, phase], destination / "command.json", timeout=120)
    returned = json.loads(output)
    for suffix, local in (("", "inventory.json"), ("-status", "status.json")):
        name = f"crash-inventory-{phase}{suffix}.json"
        capture.pull_text(run, remote / name, destination / local, allocation["device_machine"], allocation["device_exec_prefix"])
    retained = json.loads((destination / "status.json").read_text(encoding="utf-8"))
    if (not isinstance(returned, dict) or retained != returned or retained.get("phase") != phase
            or retained.get("device") != device or retained.get("capture_complete") is not True
            or retained.get("calibrated") is not False or retained.get("reports_complete") is not False
            or type(retained.get("monotonic_start_ns")) is not int or type(retained.get("monotonic_end_ns")) is not int
            or retained["monotonic_end_ns"] < retained["monotonic_start_ns"]
            or (previous is not None and retained["monotonic_start_ns"] < previous.get("monotonic_end_ns", 0))):
        raise ValueError("retained uncalibrated crash inventory is inconsistent")
    return retained


def allocated_core_status(run_dir, phase, allocation, hello_core_id, capture, runner, *, bundle_loader, status_reader, write_status):
    """Probe only the allocated namespace and invalidate any boot replacement."""
    if phase == "before-attach" and hello_core_id is not None: raise ValueError("pre-connect sample cannot claim an app hello")
    import subprocess
    import time
    bundle = bundle_loader()
    try:
        namespace = bundle.validate_host_namespace(allocation)
    except bundle.EvidenceError as error:
        raise ValueError(str(error)) from error
    if phase not in ("preflight", "before-attach", "after-fill", "after-returns") and not re.fullmatch(r"(?:cleanup|qa)-[A-Za-z0-9_-]{1,64}-[0-9]{6}", phase):
        raise ValueError("invalid allocated core sample phase")
    run = Path(run_dir).resolve(strict=True)
    receipt = run / f"core-status-{phase}-receipt.json"
    raw = run / f"core-status-{phase}.json"
    if (run / "core-invalidation.json").exists():
        raise ValueError("allocated core was invalidated; automatic retry is forbidden")
    if receipt.exists() or raw.exists():
        raise ValueError("refuse to reuse allocated core status")
    expected = namespace["expected_host_core"]
    start_wall = time.time_ns() // 1_000_000
    start_mono = time.monotonic_ns() // 1_000_000
    if phase != "preflight":
        with (run / "core-status-preflight-receipt.json").open(encoding="utf-8") as stream:
            baseline = json.load(stream)
        if baseline.get("complete") is not True or not isinstance(baseline.get("identity"), dict):
            raise ValueError("preflight core identity is missing")
        expected = dict(baseline["identity"], elapsed_ms=max(0, start_mono - baseline["monotonic_start_ms"]))
    command = ["python3", "-I", "-B", "-c", bundle.HOST_CORE_PROBE,
               namespace["host_run_dir"], namespace["host_runtime_dir"], namespace["host_state_dir"],
               namespace["host_socket"], namespace["core_session"], json.dumps(expected)]
    outcome = {"phase":phase, "complete":False, "error":None}
    try:
        output = capture.run_literal(allocation["host_exec_prefix"], command,
                                     run / f"core-status-{phase}-command.json", runner=runner or subprocess.run,
                                     timeout=180)
        probe = json.loads(output)
        write_status(raw, probe)
        if not isinstance(probe, dict) or probe.get("error") is not None or probe.get("connected") is not True:
            raise ValueError(f"allocated core probe failed: {probe.get('error') if isinstance(probe, dict) else 'invalid response'}")
        end_wall = time.time_ns() // 1_000_000
        end_mono = time.monotonic_ns() // 1_000_000
        identity = capture.core_identity(probe["status"], (start_wall + end_wall) // 2, hello_core_id)
        identity["core_id"] = identity["core_id"].lower()
        identity["holder_instance"] = identity["holder_instance"].lower()
        if phase != "preflight":
            capture.check_core_continuity(expected, identity, expected["elapsed_ms"])
        outcome.update(complete=True, identity=identity, hello_verified=hello_core_id is not None,
                       wall_start_ms=start_wall, wall_end_ms=end_wall,
                       monotonic_start_ms=start_mono, monotonic_end_ms=end_mono)
    except (capture.CaptureError, OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        outcome["error"] = str(error)
        write_status(run / "core-invalidation.json", {"phase":phase, "error":str(error), "resume_allowed":False})
        if (run / "run-status.json").is_file():
            state = status_reader(run)
            state.update(phase="incomplete", failure=f"core invalidated at {phase}: {error}",
                         owner_action="wait for the controller; do not continue the run",
                         updated_at=datetime.now(timezone.utc).isoformat())
            write_status(run / "run-status.json", state)
    write_status(receipt, outcome)
    if not outcome["complete"]:
        raise ValueError(outcome["error"])
    return outcome
