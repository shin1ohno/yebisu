#!/usr/bin/env python3
"""Pilot (never merged): runs IdlePilotQA in blocks of `variant:seconds` on one disposable Simulator
and counts the 60 s animation stalls of each block.

  baseline     the app and XCTest as they are
  runner       the guard in the test runner (QAIdleGuard)
  noanim       UIView animations off in the app
  trace        the recorder that names the animation without a stop
  balance      the recorder plus one stop for each start that can no longer stop
  leak         a stall made on purpose; leak-runner: the same with the guard"""
import collections
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[3]
IOS = ROOT / "scripts/ios"
OUT = ROOT / "target/idle-pilot"
APP = "com.shin1ohno.yebisu"
MODES = {"noanim": "noanim", "trace": "trace", "balance": "balance", "leak": "leak", "leak-runner": "leak"}
STALL = "App animations complete notification not received"
SHOWN = ("PILOT ", "QA-IDLE-", STALL, "Test Case", "rror:")
APP_EVENTS = ("stuck", "cleared", "freed-open", "double-start", "balanced", "animations", "leaked", "hook")


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(*args, **options):
    print("PILOT COMMAND", " ".join(map(str, args)), flush=True)
    return subprocess.run(list(map(str, args)), cwd=ROOT, check=True, text=True, **options)


def exposed(cycles):
    """The cycles that began while their app process was clean. A stuck count never recovers, so the
    cycles after the first stall of a process say nothing about how often a stall begins."""
    stuck, count = set(), 0
    for cycle in cycles:
        if cycle["pid"] in stuck:
            continue
        count += 1
        if cycle.get("stuck") or cycle["stalled"]:
            stuck.add(cycle["pid"])
    return count


def inactive(variant, lines, app):
    """Why this block did not measure its variant, or None: a hook that never loaded is a baseline."""
    if variant.endswith("runner") and not any("PILOT GUARD installed" in line for line in lines):
        return "the guard was not installed"
    mode = MODES.get(variant)
    if mode is None:
        return "the pilot library was loaded" if app else None
    launches = [record for record in app if record["event"] == "load"]
    if not launches or any(record["mode"] != mode for record in launches):
        return "the pilot library was not loaded"
    pids = {record["pid"] for record in launches}
    proof = {"noanim": lambda r: r["event"] == "animations" and not r["enabled"],
             "leak": lambda r: r["event"] == "leaked" and r["after"]}.get(
        mode, lambda r: r["event"] == "hook" and r["start"] and r["stop"])
    active = {record["pid"] for record in app if proof(record)}
    if mode == "leak":
        return None if active else "no count was leaked"
    return None if active == pids else f"{len(pids - active)} of {len(pids)} launches ran without it"


def summary(lines):
    """What one block's output says: cycles, stalls and the longest and median event times."""
    records, stuck = [], set()
    for line in lines:
        if "QA-IDLE-STUCK {" in line:
            stuck.add(json.loads(line.split("QA-IDLE-STUCK ", 1)[1])["pid"])
        elif "PILOT {" in line:
            records.append(json.loads(line.split("PILOT ", 1)[1]))
            if records[-1]["kind"] == "cycle":
                records[-1]["stuck"] = records[-1].get("pid") in stuck
    cycles = [r for r in records if r["kind"] == "cycle" and "error" not in r]
    events = sorted(value for r in cycles for value in [r.get("escape", 0), r.get("tap", 0), *r["clicks"]] if value)
    return {
        "launches": sum(r["kind"] == "launch" for r in records),
        "stalled_launches": sum(r["kind"] == "launch" and r["stalled"] for r in records),
        "exposed_cycles": exposed(cycles),
        "issues": sum(r["kind"] == "issue" for r in records),
        "launch_failures": sum(r["kind"] == "launch-failed" for r in records),
        "cycles": len(cycles),
        "cycles_without_menu": sum(not r.get("menu", True) for r in cycles),
        "cycle_errors": sum(r["kind"] == "cycle" and "error" in r for r in records),
        "stalled_cycles": sum(r["stalled"] for r in cycles),
        "stall_lines": sum(STALL in line for line in lines),
        "guard_hits": sum("QA-IDLE-STUCK" in line for line in lines),
        "late": sum("QA-IDLE-LATE" in line for line in lines),
        "caught_event_max": max((value for r in cycles if r["stuck"] for value in [r.get("escape", 0), r.get("tap", 0), *r["clicks"]]), default=None),
        "event_median": events[len(events) // 2] if events else None,
        "event_max": events[-1] if events else None,
        "done": any(r["kind"] == "done" for r in records),
    }


def block(index, variant, seconds, device, products, dylib):
    name = f"{index:02d}-{variant}"
    directory = OUT / name
    directory.mkdir(parents=True)
    container = Path(subprocess.check_output(["xcrun", "simctl", "get_app_container", device, APP, "data"], text=True).strip())
    for record in ["idle-pilot.jsonl", "p0-smoke.jsonl"]:
        (container / "Documents" / record).unlink(missing_ok=True)
    environment = {**os.environ, "TEST_RUNNER_IDLE_PILOT_VARIANT": variant, "TEST_RUNNER_IDLE_PILOT_SECONDS": str(seconds),
                   "TEST_RUNNER_IDLE_PILOT_MODE": MODES.get(variant, ""), "TEST_RUNNER_IDLE_PILOT_DYLIB": str(dylib)}
    command = ["xcodebuild", "test-without-building", "-project", str(IOS / "smoke-qa/SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle",
               "-destination", "id=" + device, "-derivedDataPath", str(products), "-resultBundlePath", str(directory / "result.xcresult"),
               "CODE_SIGNING_ALLOWED=NO", "-only-testing:SmokeOracle/IdlePilotQA/testCycles"]
    print(f"PILOT BLOCK {name} {seconds} s", flush=True)
    lines, started, limit = [], time.monotonic(), seconds + 420
    process = subprocess.Popen(command, cwd=ROOT, env=environment, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    timer = threading.Timer(limit, process.kill)
    timer.start()
    with (directory / "xctest.log").open("w") as log:
        for line in process.stdout:
            log.write(line)
            lines.append(line)
            if any(text in line for text in SHOWN):
                print(f"  {time.monotonic() - started:7.1f} {line.strip()[:420]}", flush=True)
    code = process.wait()
    timer.cancel()
    if time.monotonic() - started > limit:
        print(f"PILOT BLOCK {name} ran over its {limit} s and was stopped", flush=True)
    subprocess.run(["xcrun", "simctl", "terminate", device, APP], check=False, capture_output=True)
    for record in ["idle-pilot.jsonl", "p0-smoke.jsonl"]:
        if (container / "Documents" / record).is_file():
            shutil.copyfile(container / "Documents" / record, directory / record)
    app_file = directory / "idle-pilot.jsonl"
    app_lines = app_file.read_text(errors="replace").splitlines() if app_file.is_file() else []
    app = [json.loads(line) for line in app_lines if line.startswith("{") and line.endswith("}")]
    result = {"block": name, "variant": variant, "seconds": seconds, "exit": code, **summary(lines),
              "app_events": collections.Counter(record["event"] for record in app),
              "repaired": sum(record.get("told", 0) for record in app), "invalid": inactive(variant, lines, app)}
    print("PILOT RESULT " + json.dumps(result, sort_keys=True), flush=True)
    for line in app_lines:
        if any(f'"event":"{event}"' in line for event in APP_EVENTS):
            print("  APP " + line[:3000], flush=True)
    return result


def main():
    blocks = [(name, int(seconds)) for name, seconds in (part.split(":") for part in sys.argv[1].split())]
    OUT.mkdir(parents=True)
    # The quick builds first: a mistake in them fails before the seven-minute Rust build.
    dylib = OUT / "IdlePilot.dylib"
    run("xcrun", "--sdk", "iphonesimulator", "clang", "-dynamiclib", "-fobjc-arc", "-O1", "-Wall", "-target", "arm64-apple-ios26.0-simulator",
        "-framework", "UIKit", "-framework", "Foundation", "-framework", "QuartzCore", "-o", dylib, IOS / "idle-pilot/IdlePilot.m")
    smoke = load("ci_smoke", IOS / "ci-smoke.py")
    sim_ready = load("sim_ready", IOS / "sim_ready.py")
    devices = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "--json", "devices", "available"], text=True))["devices"]
    device_type, runtime = smoke.select_template(devices)
    device = subprocess.check_output(["xcrun", "simctl", "create", "idle pilot", device_type, runtime], text=True).strip()
    print("PILOT SIMULATOR", device, runtime, flush=True)
    project = IOS / "smoke-qa"
    products = ROOT / "target/ios-smoke/build"
    try:
        run("xcodegen", "generate", "--spec", project / "project.yml", "--project", project)
        sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
        run("xcodebuild", "build-for-testing", "-quiet", "-project", project / "SmokeOracle.xcodeproj", "-scheme", "SmokeOracle",
            "-destination", "id=" + device, "-derivedDataPath", products, "CODE_SIGNING_ALLOWED=NO")
        bundle = run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu", stdout=subprocess.PIPE).stdout.strip().splitlines()[-1]
        run("bash", "-c", f'source scripts/ios/lib.sh; ios_sim_boot "{device}"')
        run("xcrun", "simctl", "install", device, bundle)
        results = []
        for index, (variant, seconds) in enumerate(blocks, 1):
            result = block(index, variant, seconds, device, products, dylib)
            # Classes R and R2: a test runner that never got to a test measured nothing, so it runs once more.
            if not result["done"] and sim_ready.runner_never_started((OUT / result["block"] / "xctest.log").read_text()):
                print(f"PILOT BLOCK {result['block']}: the test runner never started; once more", flush=True)
                result = block(index + 50, variant, seconds, device, products, dylib)
            results.append(result)
            (OUT / "results.json").write_text(json.dumps(results, indent=1))
        totals = collections.defaultdict(collections.Counter)
        for result in results:
            if result["invalid"]:
                print("PILOT INVALID", result["block"], result["invalid"], flush=True)
                continue
            for key in ("launches", "stalled_launches", "cycles", "exposed_cycles", "stalled_cycles", "repaired", "stall_lines", "guard_hits", "cycles_without_menu", "launch_failures", "issues"):
                totals[result["variant"]][key] += result[key]
        for variant, counts in totals.items():
            print("PILOT TOTAL", variant, json.dumps(counts, sort_keys=True), flush=True)
        if not all(result["done"] and not result["invalid"] for result in results):
            sys.exit("PILOT: a block did not finish or did not run its variant")
    finally:
        subprocess.run(["xcrun", "simctl", "shutdown", device], check=False)
        subprocess.run(["xcrun", "simctl", "delete", device], check=False)


if __name__ == "__main__":
    main()
