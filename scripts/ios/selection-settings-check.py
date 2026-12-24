#!/usr/bin/env python3
"""SH1-151: real strip taps, rendered labels, disk and fresh-process restore."""
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import time

_ready_spec = importlib.util.spec_from_file_location("sim_ready", Path(__file__).with_name("sim_ready.py"))
sim_ready = importlib.util.module_from_spec(_ready_spec)
_ready_spec.loader.exec_module(sim_ready)
_budget_spec = importlib.util.spec_from_file_location("resend_budget", Path(__file__).with_name("resend_budget.py"))
resend_budget = importlib.util.module_from_spec(_budget_spec)
_budget_spec.loader.exec_module(resend_budget)

ROOT = Path(__file__).resolve().parents[2]
_live_spec = importlib.util.spec_from_file_location("live_jsonl", Path(__file__).with_name("live_jsonl.py"))
live_jsonl = importlib.util.module_from_spec(_live_spec)
_live_spec.loader.exec_module(live_jsonl)


def run(*args, **kwargs):
    print("SH1-151 COMMAND", list(args), flush=True)
    if args[:2] == ("xcodebuild", "test"):
        # Once more when xcodebuild found no device or its test runner never got to a test (sim_ready.run_test).
        result = sim_ready.run_test(args, lambda: subprocess.run(args, text=True, capture_output=True, **kwargs))
    else:
        result = subprocess.run(args, text=True, capture_output=True, **kwargs)
    print(result.stdout, flush=True)
    print(result.stderr, flush=True)
    if args[:2] == ("xcodebuild", "test"):
        resend_budget.record(Path(__file__).stem, result.stdout)  # issue #142 stage 4: the job's resend budget
    result.check_returncode()
    return result


def terminate(device):
    """Stops the app so none of its files is read while it may still write (UI test redesign S2/S4:
    files are read only after terminate). Exit 3 is simctl's 'nothing to terminate'."""
    result = subprocess.run(["xcrun", "simctl", "terminate", device, "com.shin1ohno.yebisu"], text=True, capture_output=True)
    print("SH1-151 terminate before reading the app's files: exit", result.returncode, (result.stderr or "").strip(), flush=True)
    if result.returncode not in (0, 3):
        raise RuntimeError("could not terminate the app before reading its files (simctl exit %d)" % result.returncode)


def validate(records, saved):
    loaded = [r for r in records if r.get("kind") == "settings-loaded"]
    if len(loaded) != 2:
        raise ValueError("expected two process loads")
    if (loaded[0].get("drag_select"), loaded[0].get("copy_on_select")) != (True, False):
        raise ValueError("fresh defaults must be Drag and Manual")
    if (loaded[1].get("drag_select"), loaded[1].get("copy_on_select")) != (False, True):
        raise ValueError("relaunch must restore both strip edits")
    expected = dict(version=1, language="en-US", theme="owner-default", compact=False, terminal_priority=False,
                    board_hidden=False, drag_select=False, copy_on_select=True, terminal_font_size=None, terminal_font_family="SauceCodePro Nerd Font Mono")
    # settings/store.rs::save always writes Policy::encode, including defaults.
    expected["notifications"] = dict(route="off", sound=True, volume=50, muted=False, quiet=None)
    if saved != expected:
        raise ValueError("receiving file must contain both strip edits and unchanged settings")


def main():
    directory = ROOT / "target/ios-selection-settings" / time.strftime("%Y%m%d-%H%M%S")
    directory.mkdir(parents=True)
    bundle = run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu", cwd=ROOT)
    device = subprocess.check_output(["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"'], cwd=ROOT, text=True).split()[0]
    run("xcrun", "simctl", "install", device, bundle.stdout.strip().splitlines()[-1])
    terminate(device)  # an earlier check's app may still run; the baseline count is read after it stops
    container = Path(subprocess.check_output(["xcrun", "simctl", "get_app_container", device, "com.shin1ohno.yebisu", "data"], text=True).strip())
    settings = container / "Library/Application Support/herdr/gpui/sh1-151-qa"
    # Reset only this oracle's isolated namespace; preserve ordinary app state.
    if settings.exists():
        shutil.rmtree(settings)
    observations = container / "Documents/selection-settings.jsonl"
    previous = live_jsonl.count_lines(observations)
    project = ROOT / "scripts/ios/smoke-qa"
    run("xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project))
    # Class D (issue #142 stage 4): a new Simulator can be missing from xcodebuild's list for a while.
    sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
    result = directory / "result.xcresult"
    try:
        try:
            tested = run("xcodebuild", "test", "-project", str(project / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle", "-destination", "id=" + device, "-derivedDataPath", str(ROOT / "target/ios-smoke/build"), "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO", "-only-testing:SmokeOracle/SmokeQA/testSH1151SelectionSettings()")
        finally:
            # Stop the app before its files are read, also when XCTest failed.
            terminate(device)
        if "testSH1151SelectionSettings]' passed" not in tested.stdout:
            raise RuntimeError("SH1-151 XCTest did not execute and pass")
        export = directory / "attachments"
        run("xcrun", "xcresulttool", "export", "attachments", "--path", str(result), "--output-path", str(export))
        for test in json.loads((export / "manifest.json").read_text()):
            for attachment in test["attachments"]:
                for stage in ["fresh", "restored"]:
                    if attachment["suggestedHumanReadableName"].startswith("sh1-151-" + stage + "_0_"):
                        shutil.copyfile(export / attachment["exportedFileName"], directory / (stage + ".png"))
        records = live_jsonl.read_records(observations, previous)
        saved = json.loads((settings / "yebisu-settings.json").read_text())
        validate(records, saved)
        (directory / "receipts.json").write_text(json.dumps(dict(records=records, saved=saved)))
        for stage in ["fresh", "restored"]:
            if not (directory / (stage + ".png")).is_file():
                raise RuntimeError("missing screenshot: " + stage)
        print("SH1-151 receiving-system PASS", json.dumps(saved), directory, flush=True)
    finally:
        if settings.exists():
            shutil.rmtree(settings)


if __name__ == "__main__":
    main()
