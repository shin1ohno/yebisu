#!/usr/bin/env python3
"""N panes on the Simulator: SmokeQA's testPanesCore against the mock Herdr 2 core, then the
core's own wire receipts. XCTest drives more than two panes through the ... menu (split past
two, focus panes 3 and 4, Zoom, a confirmed Close Pane, Resize mode, reattach) and confirms each
step through qa.state; this script then checks, on the receiving side, that the text typed into
panes 3 and 4 reached two distinct terminals that no other typed text reached.

  panes-check.py
"""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

_p9_spec = importlib.util.spec_from_file_location("p9_check", Path(__file__).with_name("p9-check.py"))
p9 = importlib.util.module_from_spec(_p9_spec)
_p9_spec.loader.exec_module(p9)

TYPED = (b"PN-pane3", b"PN-pane4")


def validate(wire):
    """The typed sentinels reached two distinct terminals, each exactly one."""
    by_terminal = {}
    for receipt in wire:
        if p9.is_doc(receipt) or "bytes" not in receipt:
            continue
        raw = receipt["bytes"]
        if not isinstance(raw, list) or any(type(b) is not int or not 0 <= b <= 255 for b in raw):
            raise ValueError("invalid input bytes")
        terminal = receipt.get("terminal")
        if not isinstance(terminal, str) or not terminal:
            raise ValueError("input receipt without a terminal")
        by_terminal.setdefault(terminal, bytearray()).extend(bytes(raw))
    reached = {}
    for sentinel in TYPED:
        found = [terminal for terminal, data in by_terminal.items() if sentinel in data]
        if len(found) != 1:
            raise ValueError("%s reached %d terminals: %r" % (sentinel.decode(), len(found), found))
        reached[sentinel] = found[0]
    if reached[TYPED[0]] == reached[TYPED[1]]:
        raise ValueError("panes 3 and 4 typed into one terminal %r" % reached[TYPED[0]])
    print("PANES receiving-system PASS", {k.decode(): v for k, v in reached.items()}, flush=True)
    return reached


def xcodebuild_test_command(project, device, derived_data, result):
    return ["xcodebuild", "test", "-project", str(project / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle",
            "-test-timeouts-enabled", "YES",
            "-only-testing:SmokeOracle/SmokeQA/testPanesCore()",
            "-destination", "id=" + device, "-destination-timeout", "30",
            "-derivedDataPath", str(derived_data), "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO"]


def export_screenshots(directory, result):
    export = directory / "attachments"
    p9.run("xcrun", "xcresulttool", "export", "attachments", "--path", str(result), "--output-path", str(export))
    for test in json.loads((export / "manifest.json").read_text()):
        for attachment in test["attachments"]:
            name = attachment["suggestedHumanReadableName"]
            for stem in ("panes-four", "panes-reattached"):
                if name.startswith(stem):
                    shutil.copyfile(export / attachment["exportedFileName"], directory / (stem + ".png"))


def main():
    root = Path(__file__).resolve().parents[2]
    os.chdir(root)
    directory = root / "target/ios-panes" / time.strftime("%Y%m%d-%H%M%S")
    directory.mkdir(parents=True)
    bundle = p9.run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu", capture_output=True)
    print(bundle.stderr, flush=True)
    app = bundle.stdout.strip().splitlines()[-1]
    device = subprocess.check_output(["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_resolve "$HERDR_IOS_SIMULATOR"'], text=True).split()[0]
    p9.run("xcrun", "simctl", "install", device, app)
    p9.terminate(device)
    container = Path(subprocess.check_output(["xcrun", "simctl", "get_app_container", device, "com.shin1ohno.yebisu", "data"], text=True).strip())
    wire_path = container / "Documents/p9-core-wire.jsonl"
    previous = len(wire_path.read_text().splitlines()) if wire_path.exists() else 0
    paints_path = container / "Documents/p0-smoke.jsonl"
    project = root / "scripts/ios/smoke-qa"
    p9.run("xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project))
    p9.sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
    result = directory / "result.xcresult"
    try:
        p9.run(*xcodebuild_test_command(project, device, root / "target/ios-smoke/build", result))
    finally:
        p9.terminate(device)
        for source, name in [(paints_path, "paints.jsonl"), (wire_path, "wire.jsonl")]:
            if source.is_file():
                shutil.copyfile(source, directory / name)
        try:
            export_screenshots(directory, result)
        except (subprocess.CalledProcessError, OSError, ValueError) as error:
            print(f"PANES attachment export failed: {error}", flush=True)
    if not (directory / "panes-reattached.png").is_file():
        raise ValueError("XCTest did not reach the panes-reattached screenshot step")
    wire = [json.loads(line) for line in wire_path.read_text().splitlines()[previous:]]
    validate(wire)
    (directory / "receipts.json").write_text(json.dumps({"wire": wire}))
    print("PANES evidence", directory, flush=True)


if __name__ == "__main__":
    main()
