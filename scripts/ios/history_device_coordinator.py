"""Owned case manifest and evidence preparation helpers."""

import hashlib
import json
import os
from pathlib import Path
import re


def app_manifest(allocation, validate_allocation):
    allocation = validate_allocation(allocation)
    return {"run_id": allocation["run_id"], "host": allocation["host"],
            "core_session": allocation["core_session"],
            "fixture_script": str(Path(allocation["host_run_dir"]) / "history-fixture.py"),
            "case": "primary", "panes": 4, "columns": 200, "emitted_rows": 60_000}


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
    fields = {"run_id", "host", "core_session", "fixture_script", "case", "panes", "columns", "emitted_rows"}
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
            or type(manifest["emitted_rows"]) is not int or manifest["emitted_rows"] != 60_000):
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
