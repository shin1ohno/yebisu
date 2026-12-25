#!/usr/bin/env python3
"""SH1-156: a composition that loses its place to Settings arrives once, and
letters after it need no touch: a pointer click, Select and Settings, judged by
the private peer's receipts; then the Add host fields raise the software keyboard
after a dial under the sheet. Simulator UIKit typing, not physical keyboard proof."""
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
TEST = "testSH1156PointerClickAfterDiscard"
SHEET_TEST = "testSH1156SheetFieldsKeyboard"
# Typed by the XCTest: after the click, after Select on and off, and after
# Settings closed with no touch on the terminal (R7).
EXPECTED = "clicked" + "released" + "settings"
# Marked at the terminal when Settings opened over it: it arrives, first and once.
COMPOSED = "てすと"


def run(*args, **kwargs):
    print("SH1-156 COMMAND", list(args), flush=True)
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


def typed(messages):
    """Text the terminal received, from commits and plain character keys."""
    text = []
    for message in messages:
        for event in message.get("ClientShellPaneInput", {}).get("events", []):
            if "TextCommit" in event:
                text.append(event["TextCommit"])
            key = event.get("Key")
            if key and key.get("kind") == "Press" and key.get("modifiers") == 0 and "Char" in key.get("code", {}):
                text.append(key["code"]["Char"])
    return "".join(text)


def validate(records, messages):
    discarded = [r for r in records if r.get("kind") == "sh1-156-discarded"]
    if len(discarded) != 1:
        raise ValueError(f"expected one discard fixture record, got {len(discarded)}")
    fixture = discarded[0]
    if fixture.get("marked") != COMPOSED:
        raise ValueError(f"the fixture did not leave a composition: {fixture}")
    if fixture.get("drag_select") is not True or fixture.get("select_mode") is not False:
        raise ValueError(f"expected Start: Drag with Select off before the click: {fixture}")
    reasons = [r.get("reason") for r in records if r.get("kind") == "keyboard-request"]
    if "settings-close" not in reasons:
        raise ValueError(f"closing Settings did not ask for the keyboard: {reasons}")
    text = typed(messages)
    if text.count(COMPOSED) != 1:
        raise ValueError(f"the composition arrived {text.count(COMPOSED)} times, not once: {text!r}")
    if text != COMPOSED + EXPECTED:
        raise ValueError(f"letters after the click, Select off and Settings: expected {COMPOSED + EXPECTED!r}, received {text!r}")
    print("SH1-156 PASS: letters after a pointer click, Select on/off and Settings close reached the peer", flush=True)


def terminate(device):
    """Stops the app so none of its files is read while it may still write (UI test redesign S2/S4:
    files are read only after terminate). Exit 3 is simctl's 'nothing to terminate'."""
    result = subprocess.run(["xcrun", "simctl", "terminate", device, "com.shin1ohno.yebisu"], text=True, capture_output=True)
    print("SH1-156 terminate before reading the app's files: exit", result.returncode, (result.stderr or "").strip(), flush=True)
    if result.returncode not in (0, 3):
        raise RuntimeError("could not terminate the app before reading its files (simctl exit %d)" % result.returncode)


def xcodebuild_test_command(project, device, result, test):
    return ["xcodebuild", "test", "-project", str(project / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle", "-destination", "id=" + device, "-derivedDataPath", str(ROOT / "target/ios-smoke/build"), "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO", "-only-testing:SmokeOracle/SmokeQA/" + test]


def copy_receipts(container, directory, prefix=""):
    for source, target in [("p0-smoke.jsonl", "app.jsonl"), ("p4-peer.jsonl", "peer.jsonl")]:
        if (container / "Documents" / source).is_file():
            shutil.copyfile(container / "Documents" / source, directory / (prefix + target))


def export_screenshots(result, directory, export):
    if not result.exists():
        return
    run("xcrun", "xcresulttool", "export", "attachments", "--path", str(result), "--output-path", str(export))
    for test in json.loads((export / "manifest.json").read_text()):
        for attachment in test["attachments"]:
            stage = attachment["suggestedHumanReadableName"].split("_0_")[0]
            if stage.startswith("sh1-156-") or stage == "missing-control":
                shutil.copyfile(export / attachment["exportedFileName"], directory / (stage + ".png"))


def sheet_fields(project, device, directory, container):
    """The Add host fields raise the keyboard after a dial under the sheet (qa.state's keyboard)."""
    result = directory / "sheet-fields.xcresult"
    try:
        tested = run(*xcodebuild_test_command(project, device, result, SHEET_TEST))
    finally:
        terminate(device)
        copy_receipts(container, directory, "sheet-")
        export_screenshots(result, directory, directory / "sheet-attachments")
    if SHEET_TEST + "]' passed" not in tested.stdout:
        raise RuntimeError("the Add host keyboard XCTest did not execute and pass")
    print("SH1-156 PASS: the Add host fields raised the keyboard after a dial under the sheet", flush=True)


def main():
    directory = ROOT / "target/ios-sh1-156" / time.strftime("%Y%m%d-%H%M%S")
    directory.mkdir(parents=True)
    bundle = run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu", cwd=ROOT)
    device = subprocess.check_output(["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"'], cwd=ROOT, text=True).split()[0]
    run("xcrun", "simctl", "install", device, bundle.stdout.strip().splitlines()[-1])
    terminate(device)  # an earlier check's app may still run and write the files removed here
    container = Path(subprocess.check_output(["xcrun", "simctl", "get_app_container", device, "com.shin1ohno.yebisu", "data"], text=True).strip())
    for name in ["p4-peer.jsonl", "p0-smoke.jsonl"]:
        (container / "Documents" / name).unlink(missing_ok=True)
    # The fixture's own settings namespace (settings_view.rs): start from
    # defaults, not what an earlier check in this Simulator saved.
    settings = container / "Library/Application Support/herdr/gpui/sh1-156-qa"
    if settings.exists():
        shutil.rmtree(settings)
    project = ROOT / "scripts/ios/smoke-qa"
    run("xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project))
    # Class D (issue #142 stage 4): a new Simulator can be missing from xcodebuild's list for a while.
    sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
    result = directory / "result.xcresult"
    try:
        try:
            command = xcodebuild_test_command(project, device, result, TEST)
            tested = sim_ready.run_test(command, lambda: subprocess.run(command, text=True, capture_output=True))
        finally:
            # Stop the app before its files are read, also when XCTest failed.
            terminate(device)
        print(tested.stdout, flush=True)
        resend_budget.record("sh1-156-check", tested.stdout)
        print(tested.stderr, flush=True)
        # Keep the receipts even when the XCTest failed: they show what arrived.
        copy_receipts(container, directory)
        if (directory / "peer.jsonl").is_file():
            received = live_jsonl.read_records(directory / "peer.jsonl")
            (directory / "received.txt").write_text(typed(received))
        export_screenshots(result, directory, directory / "attachments")
        if tested.returncode != 0 or TEST + "]' passed" not in tested.stdout:
            raise RuntimeError("SH1-156 XCTest did not execute and pass")
        records = live_jsonl.read_records(directory / "app.jsonl")
        messages = live_jsonl.read_records(directory / "peer.jsonl")
        validate(records, messages)
        sheet_fields(project, device, directory, container)
        print("SH1-156 receiving-system evidence", directory, flush=True)
    finally:
        if settings.exists():
            shutil.rmtree(settings)


if __name__ == "__main__":
    main()
