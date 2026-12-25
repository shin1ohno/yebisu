#!/usr/bin/env python3
"""Runs the phone app's UI tests on an iPhone and an iPad Simulator, photographs the watch app, and
collects every screenshot under its name. macOS with Xcode and xcodegen only.

    python3 scripts/bell/phone_simulator.py --work DIR

The pages show fixed sample questions; nothing here proves a push, a lock screen, a real watch or a
real host. DIR/screenshots holds the pictures, DIR/*.xcresult the results. Exit code 1 when a test
failed, after everything was collected.
"""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
PROJECT = ROOT / "phone/YebisuPhone.xcodeproj"
WATCH_APP = "com.shin1ohno.yebisu.phone.watchkitapp"
WATCH_SCENES = ("list", "approval", "highrisk", "choice", "empty", "closed")
# The first name that exists wins; any other device of the kind is taken after them.
WANTED = {
    "iphone": ("iPhone 18 Pro", "iPhone 17"),
    "ipad": ("iPad Pro 11-inch (M5)", "iPad Air 11-inch (M4)"),
    "watch": ("Apple Watch Series 12 (46mm)", "Apple Watch Series 11 (46mm)"),
}
KINDS = {"iphone": ("iOS", "iPhone"), "ipad": ("iOS", "iPad"), "watch": ("watchOS", "Apple Watch")}


def version(runtime):
    """(system, (27, 2)) of `com.apple.CoreSimulator.SimRuntime.iOS-27-2`."""
    match = re.search(r"SimRuntime\.([A-Za-z]+)-([0-9-]+)$", runtime)
    return (match[1], tuple(int(part) for part in match[2].split("-"))) if match else ("", ())


def choose(devices, kind):
    """The device of `simctl list -j devices available` to use for `kind`: the newest system first,
    then the wanted names, then any. None when there is no such device."""
    system, prefix = KINDS[kind]
    found = [(version(runtime)[1], device) for runtime, listed in devices.items() if version(runtime)[0] == system
             for device in listed if device["name"].startswith(prefix) and device.get("isAvailable", True)]
    if not found:
        return None
    newest = max(number for number, _ in found)
    names = {device["name"]: device for number, device in reversed(found) if number == newest}
    return next((names[name] for name in WANTED[kind] if name in names), names[min(names)])


def pictures(manifest):
    """(exported file, name) for each screenshot of `xcresulttool export attachments`. Xcode adds a
    counter and a UUID to the name a test gave."""
    for test in manifest:
        for item in test.get("attachments", []):
            name = re.sub(r"_\d+_[0-9A-F-]{36}(?=\.|$)", "", item.get("suggestedHumanReadableName", ""))
            if re.match(r"(iphone|ipad)-", name):
                yield item["exportedFileName"], str(Path(name).with_suffix(".png"))


def run(*command, limit=1200, **options):
    print("+", " ".join(str(part) for part in command), flush=True)
    return subprocess.run([str(part) for part in command], timeout=limit, **options)


def boot(udid):
    run("xcrun", "simctl", "boot", udid, limit=300)
    run("xcrun", "simctl", "bootstatus", udid, "-b", limit=600, check=True)


def test(kind, device, work, shots):
    boot(device["udid"])
    result = work / f"{kind}.xcresult"
    shutil.rmtree(result, ignore_errors=True)
    status = run("xcodebuild", "test-without-building", "-project", PROJECT, "-scheme", "YebisuPhone",
                 "-destination", f"id={device['udid']}", "-derivedDataPath", work / "derived",
                 "-resultBundlePath", result, "CODE_SIGNING_ALLOWED=NO", limit=2400).returncode
    exported = work / f"{kind}-attachments"
    shutil.rmtree(exported, ignore_errors=True)
    run("xcrun", "xcresulttool", "export", "attachments", "--path", result, "--output-path", exported)
    manifest = exported / "manifest.json"
    if manifest.is_file():
        for source, name in pictures(json.loads(manifest.read_text())):
            shutil.copy(exported / source, shots / name)
    run("xcrun", "simctl", "shutdown", device["udid"])
    return status


def watch(device, work, shots):
    app = next((work / "derived/Build/Products").glob("*-watchsimulator/*.app"), None)
    if app is None:
        print("::error::the watch app was not built")
        return 1
    boot(device["udid"])
    run("xcrun", "simctl", "install", device["udid"], app, check=True)
    for scene in WATCH_SCENES:
        run("xcrun", "simctl", "launch", "--terminate-running-process", device["udid"], WATCH_APP,
            "-sample", scene, "-AppleLanguages", "(ja)", "-AppleLocale", "ja_JP", check=True)
        time.sleep(6)
        run("xcrun", "simctl", "io", device["udid"], "screenshot", shots / f"watch-{scene}.png", check=True)
    run("xcrun", "simctl", "shutdown", device["udid"])
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--work", type=Path, required=True)
    work = parser.parse_args().work.resolve()
    shots = work / "screenshots"
    shots.mkdir(parents=True, exist_ok=True)
    listed = run("xcrun", "simctl", "list", "-j", "devices", "available", capture_output=True, text=True, check=True)
    devices = json.loads(listed.stdout)["devices"]
    chosen = {kind: choose(devices, kind) for kind in KINDS}
    for kind, device in chosen.items():
        print(kind, device and (device["name"], device["udid"]), flush=True)
    if None in chosen.values():
        sys.exit("a Simulator is missing")
    run("xcodegen", "generate", "--quiet", "--spec", ROOT / "phone/project.yml", check=True)
    run("xcodebuild", "build-for-testing", "-project", PROJECT, "-scheme", "YebisuPhone",
        "-destination", "generic/platform=iOS Simulator", "-derivedDataPath", work / "derived",
        "CODE_SIGNING_ALLOWED=NO", "-quiet", limit=1800, check=True)
    failed = {kind: test(kind, chosen[kind], work, shots) for kind in ("iphone", "ipad")}
    failed["watch"] = watch(chosen["watch"], work, shots)
    print("pictures:", len(list(shots.glob("*.png"))), "results:", failed, flush=True)
    sys.exit(1 if any(failed.values()) else 0)


if __name__ == "__main__":
    main()
