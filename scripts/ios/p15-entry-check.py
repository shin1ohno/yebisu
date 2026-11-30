#!/usr/bin/env python3
"""Exact-head installed entry UI and post-termination receiving oracle."""
import argparse
import hashlib
import importlib.util
import json
import os
import plistlib
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def bundle_hashes(app):
    app = Path(app)
    info = app / "Info.plist"
    with info.open("rb") as stream:
        plist = plistlib.load(stream)
    if plist.get("CFBundleIdentifier") != "com.shin1ohno.yebisu" or plist.get("CFBundleExecutable") != "yebisu":
        raise ValueError("unexpected bundle identifier or executable")
    return {name: hashlib.sha256((app / name).read_bytes()).hexdigest() for name in ("yebisu", "Info.plist")}


def verify_bundles(built, installed):
    before = bundle_hashes(built)
    after = bundle_hashes(installed)
    if before != after:
        raise ValueError("installed bundle hashes differ from exact-head build")
    return before


def build_owned(directory, source, device, environment, head):
    def clean_head():
        current = run(["git", "-C", str(source), "rev-parse", "HEAD"], environment).stdout.strip()
        dirty = run(["git", "-C", str(source), "status", "--porcelain", "--untracked-files=all"], environment).stdout.strip()
        if current != head or dirty:
            raise ValueError("source head changed or checkout is dirty")
    clean_head()
    result = run(["bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu",
                  "--features", "test-support"], environment)
    lines = result.stdout.strip().splitlines()
    if not lines:
        raise ValueError("bundle build did not report its output path")
    app = Path(lines[-1]).resolve(strict=True)
    target = Path(environment["CARGO_TARGET_DIR"]).resolve(strict=True)
    if app != target / "aarch64-apple-ios-sim/debug/yebisu.app":
        raise ValueError("bundle came from an unexpected target directory")
    clean_head()
    built = bundle_hashes(app)
    run(["xcrun", "simctl", "install", device, str(app)], environment)
    installed_output = run(["xcrun", "simctl", "get_app_container", device,
                            "com.shin1ohno.yebisu", "app"], environment).stdout.strip()
    if not installed_output:
        raise ValueError("installed application container is missing")
    installed = Path(installed_output).resolve(strict=True)
    hashes = verify_bundles(app, installed)
    if hashes != built:
        raise ValueError("built bundle changed during installation")
    binding = {"head": head, "device": device, "app": str(app), "installed": str(installed),
               "sha256": hashes, "scope": "installed bundle identical to the exact-head build (hash), structural Mach-O admission not applied to dynamic apps"}
    (directory / "binding.json").write_text(json.dumps(binding, indent=2) + "\n")
    return binding


def read_jsonl(path, offset):
    if not path.exists():
        return []
    lines = path.read_text().splitlines()
    return [json.loads(line) for line in lines[offset:]]


def attachment(manifest, root):
    matches = []
    for test in manifest:
        for item in test["attachments"]:
            name = item["suggestedHumanReadableName"]
            if re.fullmatch(r"p15-entry-ui_\d+_[0-9A-F-]{36}\.json", name):
                matches.append(Path(root) / item["exportedFileName"])
    if len(matches) != 1:
        raise ValueError("expected exactly one entry UI attachment")
    return matches[0]


def run(arguments, environment, *, required=True):
    print("ENTRY COMMAND", arguments, flush=True)
    result = subprocess.run(arguments, cwd=ROOT, env=environment, text=True, capture_output=True)
    print(result.stdout, flush=True)
    print(result.stderr, flush=True)
    if required:
        result.check_returncode()
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--own-root", type=Path, required=True)
    parser.add_argument("--expected-head", required=True)
    parser.add_argument("--simulator", required=True)
    parser.add_argument("--host-evidence", type=Path)
    args = parser.parse_args()
    session = load("provenance_session", ROOT / "scripts/ios/provenance_session.py")
    theme = load("p15_theme", ROOT / "scripts/ios/p15-check.py")
    oracle = load("p15_entry_oracle", ROOT / "scripts/ios/p15_entry_oracle.py")
    environment = os.environ.copy()
    own, evidence = theme.admit_owned(session, args, environment)
    evidence.mkdir(exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="p15-entry-", dir=evidence))
    provenance = out / "provenance"
    provenance.mkdir()
    target = out / "cargo-target"
    target.mkdir()
    project = out / "smoke-qa"
    shutil.copytree(ROOT / "scripts/ios/smoke-qa", project,
                    ignore=shutil.ignore_patterns("*.xcodeproj", "__pycache__"))
    derived = out / "DerivedData"
    environment.update(CARGO_TARGET_DIR=str(target.resolve()), YEBISU_OWN_ROOT=str(own),
                       YEBISU_EXPECTED_HEAD=args.expected_head,
                       HERDR_IOS_SIMULATOR=args.simulator, PYTHONDONTWRITEBYTECODE="1")
    environment.pop("HERDR_IOS_TEAM", None)
    environment.pop("YEBISU_BUNDLE_PROVENANCE_DIR", None)
    run(["uptime"], environment)
    boot = run(["xcrun", "simctl", "boot", args.simulator], environment, required=False)
    if boot.returncode and "current state: Booted" not in boot.stderr:
        boot.check_returncode()
    run(["xcrun", "simctl", "bootstatus", args.simulator, "-b"], environment)
    binding = build_owned(provenance, ROOT, args.simulator, environment, args.expected_head)
    if binding["device"] != args.simulator or not all(binding.get(key) for key in ("app", "installed", "sha256", "scope")):
        raise ValueError("installed binding incomplete or wrong device")
    container = Path(run(["xcrun", "simctl", "get_app_container", args.simulator,
                          "com.shin1ohno.yebisu", "data"], environment).stdout.strip())
    fixture = container / "Library/Application Support/herdr/gpui/p15-entry-qa"
    fixture.mkdir(parents=True, exist_ok=True)
    settings = fixture / "yebisu-settings.json"
    if settings.exists() or (fixture / "yebisu-host-settings-files.json").exists():
        raise ValueError("entry fixture root is not fresh")
    settings.write_text(json.dumps(theme.SEED))
    peer = container / "Documents/p4-peer.jsonl"
    before = len(peer.read_text().splitlines()) if peer.exists() else 0
    (out / "execution-paths.json").write_text(json.dumps({"source": str(ROOT), "head": args.expected_head,
        "device": args.simulator, "binding": binding, "fixture": str(fixture), "peer_offset": before}, indent=2))
    run(["xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project)], environment)
    result_path = out / "entry.xcresult"
    tested = None
    terminated = False
    try:
        run(["uptime"], environment)
        tested = run(["xcodebuild", "test", "-project", str(project / "SmokeOracle.xcodeproj"),
                      "-scheme", "SmokeOracle", "-destination", "id=" + args.simulator,
                      "-derivedDataPath", str(derived), "-resultBundlePath", str(result_path),
                      "CODE_SIGNING_ALLOWED=NO", "-only-testing:SmokeOracle/SmokeQA/testP15HostFileEntry"],
                     environment, required=False)
        (out / "xctest.log").write_text(tested.stdout + tested.stderr)
    finally:
        termination = run(["xcrun", "simctl", "terminate", args.simulator, "com.shin1ohno.yebisu"], environment, required=False)
        terminated = termination.returncode in (0, 3)
        (out / "termination.json").write_text(json.dumps({"returncode": termination.returncode, "terminated": terminated}))
        if peer.exists():
            shutil.copyfile(peer, out / "peer.raw.jsonl")
        sidecar = fixture / "yebisu-host-settings-files.json"
        if sidecar.exists():
            shutil.copyfile(sidecar, out / "sidecar.json")
        if result_path.exists():
            run(["xcrun", "xcresulttool", "export", "attachments", "--path", str(result_path),
                 "--output-path", str(out / "attachments")], environment, required=False)
    if tested is None or tested.returncode or "testP15HostFileEntry]' passed" not in tested.stdout:
        raise ValueError("entry XCTest did not execute and pass; raw evidence retained in " + str(out))
    manifest = json.loads((out / "attachments/manifest.json").read_text())
    ui = json.loads(attachment(manifest, out / "attachments").read_text())
    (out / "ui.json").write_text(json.dumps(ui, indent=2))
    disk = json.loads((out / "sidecar.json").read_text())
    messages = read_jsonl(out / "peer.raw.jsonl", before)
    host = json.loads(args.host_evidence.read_text()) if args.host_evidence else None
    report = oracle.validate(disk, messages, ui, terminated=terminated, host_evidence=host)
    (out / "report.json").write_text(json.dumps(report, indent=2))
    print("ENTRY EVIDENCE", out, flush=True)


if __name__ == "__main__":
    main()
