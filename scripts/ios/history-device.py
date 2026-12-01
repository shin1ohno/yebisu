#!/usr/bin/env python3
"""Coordinate a retained physical-iPad history measurement run."""

import argparse
import importlib.util
import json
from pathlib import Path
import sys

_spec = importlib.util.spec_from_file_location("history_device_runtime", Path(__file__).with_name("history_device_runtime.py"))
_runtime = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_runtime)

_RUNTIME_EXPORTS = ('atomic_json', 'qa_module', 'calibration_status', 'status', 'new_run', 'capture_module', 'bundle_module', 'coordinator_module', 'recorder_module', 'allocated_core_status', 'validate_allocation', 'prepare_coordinator', 'bootstrap_preflight', 'app_manifest', 'matrix_cases', 'validate_app_manifest', 'device_calibration_preflight', 'device_calibration_trace', 'device_history_snapshot', 'stage_host_fixture', 'start_calibration_preflight', 'prepare_matrix_case', 'coordinate_matrix_case', 'coordinate_snapshot', 'status_for_snapshot', 'cleanup_fixtures', 'owner_install', 'run_prepared_primary')
for _name in _RUNTIME_EXPORTS:
    globals()[_name] = getattr(_runtime, _name)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    preflight = commands.add_parser("preflight")
    locations = preflight.add_mutually_exclusive_group(required=True)
    locations.add_argument("--root", type=Path)
    locations.add_argument("--run-dir", type=Path)
    preflight.add_argument("--allocation", type=Path)
    install = commands.add_parser("install")
    install.add_argument("--root", type=Path, required=True)
    install.add_argument("--run-id", required=True)
    install.add_argument("--device", default="M5")
    install.add_argument("--team", required=True)
    device_preflight = commands.add_parser("device-preflight")
    device_preflight.add_argument("--run-dir", type=Path, required=True)
    device_preflight.add_argument("--device", required=True)
    device_preflight.add_argument("--manifest-json", required=True)
    calibrate = commands.add_parser("device-calibration")
    calibrate.add_argument("--run-dir", type=Path, required=True)
    snapshot = commands.add_parser("device-snapshot")
    snapshot.add_argument("--run-dir", type=Path, required=True)
    snapshot.add_argument("--index", type=int, required=True)
    device_case = commands.add_parser("device-case")
    device_case.add_argument("--primary-dir", type=Path, required=True)
    device_case.add_argument("--previous-dir", type=Path, required=True)
    device_case.add_argument("--run-dir", type=Path, required=True)
    device_case.add_argument("--device", required=True)
    device_case.add_argument("--manifest-json", required=True)
    device_inspection = commands.add_parser("device-inspection")
    device_inspection.add_argument("--run-dir", type=Path, required=True)
    device_inspection.add_argument("--device", required=True)
    for name in ("trace", "process", "crashes"):
        device_inspection.add_argument(f"--{name}", type=Path, required=True)
    matrix_case = commands.add_parser("matrix-case")
    matrix_case.add_argument("--run-dir", type=Path, required=True)
    matrix_case.add_argument("--index", type=int, required=True)
    for name in ("run", "status", "collect", "validate"):
        command = commands.add_parser(name)
        command.add_argument("--run-dir", type=Path, required=True)
        if name == "collect":
            command.add_argument("--index", type=int, required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "device-inspection":
            spec = importlib.util.spec_from_file_location("history_device_postgate", Path(__file__).with_name("history_device_postgate.py"))
            module = importlib.util.module_from_spec(spec); spec.loader.exec_module(module)
            outcome = module.inspect_device_evidence(args.run_dir, args.device, {name:getattr(args, name) for name in ("trace", "process", "crashes")},
                module.physical_device_inspection, qa=qa_module(), write_status=atomic_json)
            print(json.dumps(outcome, sort_keys=True))
            return 0 if outcome["complete"] else 1
        if args.command == "device-snapshot":
            print(json.dumps(device_history_snapshot(args.run_dir, args.index), sort_keys=True))
            return 0
        if args.command == "device-calibration":
            print(json.dumps(device_calibration_trace(args.run_dir), sort_keys=True))
            return 0
        if args.command == "matrix-case":
            print(json.dumps(coordinate_matrix_case(args.run_dir, args.index), sort_keys=True))
            return 0
        if args.command == "device-case":
            print(json.dumps(_runtime.dispatch_device_case(args, prepare_matrix_case, device_calibration_preflight), sort_keys=True))
            return 0
        if args.command == "device-preflight":
            data = device_calibration_preflight(args.run_dir, args.device, json.loads(args.manifest_json))
            print(json.dumps(data, sort_keys=True))
            return 0
        if args.command == "install":
            run, data = owner_install(args.root, args.device, args.team, run_id=args.run_id)
            print(run)
            if data["phase"] != "installed":
                print(f"error: {data['failure']}", file=sys.stderr)
                return 1
            return 0
        if args.command == "preflight":
            return _runtime.dispatch_preflight(args, prepare_coordinator, bootstrap_preflight, new_run, status, atomic_json)
        run = args.run_dir.resolve(strict=True)
        data = status(run)
        if args.command == "status":
            print(json.dumps(data, indent=2, sort_keys=True))
            return 0
        if args.command == "collect":
            print(json.dumps(coordinate_snapshot(run, args.index), sort_keys=True))
            return 0
        if args.command == "run" and (run / "manifest.json").is_file():
            print(json.dumps(_runtime.dispatch_run(run, start_calibration_preflight, run_prepared_primary), sort_keys=True))
            return 0
        return _runtime.dispatch_unavailable(run, data, atomic_json)
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
