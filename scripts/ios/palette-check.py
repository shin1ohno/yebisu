#!/usr/bin/env python3
"""Run option A against a disposable Simulator and validate painted/peer evidence."""
import argparse
import atexit
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]


def module(name, file):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts/ios" / file)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


oracle = module("palette_oracle", "palette-oracle.py")
live_jsonl = module("live_jsonl", "live_jsonl.py")
sim_ready = module("sim_ready", "sim_ready.py")
resend_budget = module("resend_budget", "resend_budget.py")
ci_smoke = module("ci_smoke", "ci-smoke.py")


def command(directory, label, argv, guarded=False, timeout=900):
    if guarded:
        argv = ["python3", "scripts/guarded.py", *argv]
    def run():
        return subprocess.run(argv, cwd=ROOT, capture_output=True, text=True, timeout=timeout)
    result = sim_ready.run_test(argv, run) if label.endswith("-xctest") else run()
    if label.endswith("-xctest"):
        resend_budget.record("palette-check-" + label, result.stdout)
    (directory / f"{label}.stdout").write_text(result.stdout)
    (directory / f"{label}.stderr").write_text(result.stderr)
    print(f"palette {label}: exit {result.returncode}", flush=True)
    result.check_returncode()
    return result.stdout


def wait_for_load(directory, label):
    deadline = time.monotonic() + 300
    while os.getloadavg()[0] > 18:
        current = os.getloadavg()[0]
        print(f"palette {label}: waiting for load {current:.2f} to fall to 18", flush=True)
        if time.monotonic() >= deadline:
            raise RuntimeError(f"Mac load stayed above 18 before {label} for 300 seconds")
        time.sleep(10)
    command(directory, label + "-uptime", ["uptime"])


def terminate(device):
    result = subprocess.run(["xcrun", "simctl", "terminate", device, "com.shin1ohno.yebisu"],
                            text=True, capture_output=True, timeout=30)
    if result.returncode not in (0, 3):
        raise RuntimeError(f"simulator termination failed: {result.stderr}")


def attachment(directory, result, scenario):
    export = directory / f"{scenario}-attachments"
    command(directory, f"{scenario}-attachments", ["xcrun", "xcresulttool", "export", "attachments",
                                                "--path", str(result), "--output-path", str(export)])
    matches = []
    for test in json.loads((export / "manifest.json").read_text()):
        for item in test["attachments"]:
            if item["suggestedHumanReadableName"].startswith(f"palette-{scenario}-events"):
                matches.append(export / item["exportedFileName"])
    oracle.require(len(matches) == 1, f"{scenario} event attachment missing or duplicated")
    return json.loads(matches[0].read_text())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--allow-dirty", action="store_true", help="diagnostic run only; final evidence requires a clean head")
    parser.add_argument("--case", help="run one host-style case for diagnostics only")
    args = parser.parse_args()
    if args.case and not args.allow_dirty:
        raise SystemExit("--case requires --allow-dirty; acceptance runs every case")
    if platform.system() != "Darwin":
        raise SystemExit("exclusive Mac Simulator slot required")
    namespace = (ROOT / ("target" if os.environ.get("GITHUB_ACTIONS") == "true" else ".git")).resolve()
    directory = args.output.resolve()
    if not directory.is_relative_to(namespace):
        raise SystemExit("--output must be inside the checkout-owned lease directory")
    for variable in ("CARGO_TARGET_DIR", "TMPDIR"):
        path = Path(os.environ.get(variable, "/")).resolve()
        permitted = [namespace]
        if variable == "CARGO_TARGET_DIR":
            permitted.append((ROOT / "target").resolve())
        if not any(path.is_relative_to(base) for base in permitted) or not path.is_dir():
            raise SystemExit(f"{variable} must be an existing checkout-owned directory")
    directory.mkdir(parents=True, exist_ok=False)
    head = command(directory, "head", ["git", "rev-parse", "HEAD"]).strip()
    status = command(directory, "status", ["git", "status", "--porcelain"])
    if status.strip() and not args.allow_dirty:
        raise SystemExit("palette acceptance requires a clean checkout at the tested head")
    command(directory, "xcode", ["xcodebuild", "-version"])
    compiler_log = directory / "bundle-compiler.jsonl"
    os.environ["YEBISU_P12_BUILD_MESSAGES"] = str(compiler_log)
    bundle = Path(command(directory, "bundle", ["bash", "scripts/ios/bundle.sh", "--package", "yebisu",
                                                "--bin", "yebisu", "--features", "test-support"],
                          guarded=True).strip().splitlines()[-1]).resolve()
    executable = bundle / "yebisu"
    oracle.require(executable.is_file(), "bundle executable missing")
    artifacts = [json.loads(line) for line in compiler_log.read_text().splitlines() if line.startswith("{")]
    artifacts = [item for item in artifacts if item.get("reason") == "compiler-artifact" and item.get("executable")
                 and item.get("target", {}).get("name") == "yebisu" and "bin" in item["target"].get("kind", [])]
    oracle.require(len(artifacts) == 1, "expected one compiler executable")
    artifact = artifacts[0]
    compiler = Path(artifact["executable"]).resolve()
    oracle.require(compiler.is_relative_to(Path(os.environ["CARGO_TARGET_DIR"]).resolve())
                   and "aarch64-apple-ios-sim" in compiler.parts
                   and Path(artifact["manifest_path"]).resolve() == ROOT / "crates/yebisu/Cargo.toml"
                   and "test-support" in artifact.get("features", []), "wrong compiler input")
    wait_for_load(directory, "before-simulator")
    devices = json.loads(command(directory, "devices", ["xcrun", "simctl", "list", "--json", "devices", "available"]))["devices"]
    device_type, runtime = ci_smoke.select_template(devices)
    project = ROOT / "scripts/ios/smoke-qa"
    command(directory, "xcodegen", ["xcodegen", "generate", "--spec", str(project / "project.yml"),
                                     "--project", str(project)])
    owned = []
    def cleanup():
        for device in owned:
            subprocess.run(["xcrun", "simctl", "delete", device], check=False, timeout=60)
    atexit.register(cleanup)
    verdicts = []
    tested_devices = []
    cases = (("herdr1", "ipad", "testPaletteHerdr1", "p4-peer.jsonl"),
             ("herdr1", "herdr-prefix", "testPaletteHerdr1Prefix", "p4-peer.jsonl"),
             ("herdr2", "ipad", "testPaletteHerdr2", "p9-core-wire.jsonl"),
             ("herdr2", "herdr-prefix", "testPaletteHerdr2Prefix", "p9-core-wire.jsonl"))
    if args.case:
        if args.case == "herdr2-background":
            cases = (("herdr2", "background", "testPaletteBackgroundHerdr2", "p9-core-wire.jsonl"),)
        cases = tuple(case for case in cases if f"{case[0]}-{case[1]}" == args.case)
        if len(cases) != 1:
            raise SystemExit("unknown palette diagnostic case")
    for host, style, test, peer_name in cases:
        scenario = f"{host}-{style}"
        wait_for_load(directory, scenario + "-before-simulator")
        device = command(directory, scenario + "-device", ["xcrun", "simctl", "create", "yebisu palette QA", device_type, runtime]).strip()
        tested_devices.append(device)
        # This script owns only the Simulator it just created; always clean it up.
        owned.append(device)
        command(directory, scenario + "-boot", ["xcrun", "simctl", "bootstatus", device, "-b"], timeout=600)
        command(directory, scenario + "-install", ["xcrun", "simctl", "install", device, str(bundle)])
        terminate(device)
        installed = Path(command(directory, scenario + "-installed", ["xcrun", "simctl", "get_app_container", device,
                                                            "com.shin1ohno.yebisu", "app"]).strip()) / "yebisu"
        digest = lambda path: hashlib.sha256(path.read_bytes()).hexdigest()
        oracle.require(digest(executable) == digest(installed), "installed binary differs from bundle")
        uuids = [command(directory, scenario + "-" + name + "-uuid", ["dwarfdump", "--uuid", str(path)]).strip()
                 for name, path in (("compiler", compiler), ("bundle", executable), ("installed", installed))]
        identities = [[line.split()[1] for line in item.splitlines() if line.startswith("UUID:")] for item in uuids]
        oracle.require(bool(identities[0]) and identities[0] == identities[1] == identities[2], "installed UUID differs")
        data = Path(command(directory, scenario + "-container", ["xcrun", "simctl", "get_app_container", device,
                                                       "com.shin1ohno.yebisu", "data"]).strip()) / "Documents"
        sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
        wait_for_load(directory, scenario)
        terminate(device)
        peer = data / peer_name
        peer.unlink(missing_ok=True)
        settings = data.parent / "Library/Application Support/herdr/gpui/yebisu-settings.json"
        settings.parent.mkdir(parents=True, exist_ok=True)
        settings.write_text(json.dumps({"version": 1, "language": "en-US", "compact": False,
                                        "terminal_priority": False, "board_hidden": False,
                                        "drag_select": False, "shortcut_style": "ipad" if style == "background" else style}) + "\n")
        result = directory / f"{scenario}.xcresult"
        argv = ["xcodebuild", "test", "-project", str(project / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle",
                "-test-timeouts-enabled", "YES", f"-only-testing:SmokeOracle/SmokeQA/{test}()",
                "-destination", "id=" + device, "-derivedDataPath", str(directory / "derived"),
                "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO"]
        try:
            command(directory, scenario + "-xctest", argv, guarded=True)
        finally:
            terminate(device)
            if peer.exists():
                shutil.copyfile(peer, directory / f"{scenario}-peer.jsonl")
            observation = data / "p0-smoke.jsonl"
            if observation.exists():
                shutil.copyfile(observation, directory / f"{scenario}-observation.jsonl")
        events = attachment(directory, result, scenario)
        (directory / f"{scenario}-events.json").write_text(json.dumps(events, indent=2) + "\n")
        records = live_jsonl.read_records(directory / f"{scenario}-peer.jsonl")
        verdicts.append(oracle.validate_background(events, records) if style == "background" else oracle.validate(host, events, records, style))
        command(directory, scenario + "-delete", ["xcrun", "simctl", "delete", device])
        owned.remove(device)
    (directory / "verdict.json").write_text(json.dumps({"head": head, "dirty": bool(status.strip()), "bundle_sha256": digest(executable),
                                                         "devices": tested_devices, "hosts": verdicts}, indent=2) + "\n")
    print("palette Simulator receiving-system PASS", json.dumps(verdicts), flush=True)


if __name__ == "__main__":
    main()
