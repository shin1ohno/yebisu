#!/usr/bin/env python3
"""Run on isolated hosted CI or under an exclusive Mac lease. Real OS menu + consumer + peer evidence."""
import argparse
import importlib.util
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess

_ready_spec = importlib.util.spec_from_file_location("sim_ready", Path(__file__).with_name("sim_ready.py"))
sim_ready = importlib.util.module_from_spec(_ready_spec)
_ready_spec.loader.exec_module(sim_ready)
_budget_spec = importlib.util.spec_from_file_location("resend_budget", Path(__file__).with_name("resend_budget.py"))
resend_budget = importlib.util.module_from_spec(_budget_spec)
_budget_spec.loader.exec_module(resend_budget)

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("p12_oracle", Path(__file__).with_name("p12-oracle.py"))
oracle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(oracle)
_live_spec = importlib.util.spec_from_file_location("live_jsonl", Path(__file__).with_name("live_jsonl.py"))
live_jsonl = importlib.util.module_from_spec(_live_spec)
_live_spec.loader.exec_module(live_jsonl)


def xctest_env(fault=""):
    """xcodebuild hands TEST_RUNNER_-prefixed variables to the UI test runner without
    the prefix. P12QA reads `fault`, a negative control. It waits on the app's qa.state
    (UI test redesign S5), so it no longer gets the app's Documents directory."""
    env = dict(os.environ)
    if fault:
        env["TEST_RUNNER_P12_QA_FAULT"] = fault
    return env


def terminate(device):
    """Stops the app so none of its files is read while it may still write (UI test redesign S2/S4/S5:
    files are read only after terminate). Exit 3 is simctl's 'nothing to terminate'."""
    result = subprocess.run(["xcrun", "simctl", "terminate", device, "com.shin1ohno.yebisu"], text=True, capture_output=True)
    print("P12 terminate before reading the app's files: exit", result.returncode, (result.stderr or "").strip(), flush=True)
    if result.returncode not in (0, 3):
        raise RuntimeError("could not terminate the app before reading its files (simctl exit %d)" % result.returncode)


def negative_control(directory, fault, tested, ui, screenshots, identity):
    """A control that must fail by name without a resend (drop-pick-twice, offset-pick): the run passes
    only when XCTest or the oracle failed naming its case and words (oracle.failed_as_expected); a run
    that passed, or failed for another reason, fails here. Never used without P12_QA_FAULT."""
    failure = (directory / "xctest.stdout").read_text()
    oracle_error = ""
    if ui is not None:
        try:
            oracle.validate(live_jsonl.read_records(directory / "app.jsonl"), live_jsonl.read_records(directory / "peer.jsonl"),
                            ui, screenshots)
        except (OSError, ValueError) as error:
            oracle_error = str(error)
    if tested.returncode == 0 and not oracle_error:
        raise SystemExit(f"negative control {fault} did not fail: the pick it disturbs succeeded")
    if not oracle.failed_as_expected(fault, failure + "\n" + oracle_error, ui or []):
        raise SystemExit(f"negative control {fault} failed, but not by its name or with a resend; oracle: {oracle_error!r}")
    words, case = oracle.expected_failure(fault)
    line = next((line for line in (failure + "\n" + oracle_error).splitlines() if words in line and f"case {case}" in line), "")
    try:
        retries = oracle.validate_retries(ui) if ui is not None else None
    except ValueError as error:
        retries = {"invalid": str(error)}
    verdict = {"negative_control": "failed as expected", "failure": line.strip(), "xctest_exit": tested.returncode,
               "retries": retries, **identity}
    (directory / "verdict.json").write_text(json.dumps(verdict, indent=2) + "\n")
    print(json.dumps(verdict), flush=True)


def command_runner(directory):
    """A function that runs one command, keeps its output as <label>.stdout and .stderr in `directory`, and lists it
    in steps.json."""
    steps = []

    def run(label, command, guarded=False, check=True, env=None):
        if guarded:
            command = ["python3", "scripts/guarded.py", *command]
        if label.startswith("xctest"):
            # Once more when xcodebuild found no device or its test runner never got to a test (sim_ready.run_test).
            result = sim_ready.run_test(command, lambda: subprocess.run(command, cwd=ROOT, capture_output=True, text=True, env=env))
        else:
            result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, env=env)
        (directory / f"{label}.stdout").write_text(result.stdout)
        (directory / f"{label}.stderr").write_text(result.stderr)
        steps.append({"label": label, "command": command, "exit": result.returncode})
        (directory / "steps.json").write_text(json.dumps(steps, indent=2) + "\n")
        print(f"P12 {label}: exit {result.returncode}", flush=True)
        if check:
            result.check_returncode()
        return result
    return run


def require_logged(resends, retries, name):
    """Every resend of the UI test is in its own event log. sim_ready.run_test's resends cannot be: no test ran."""
    sent = [resend for resend in resends if resend.get("kind") not in resend_budget.RUN_RETRIES]
    logged = sum(len(entries) for entries in retries.values())
    oracle.require(len(sent) == logged, f"{name} QA-RESEND lines ({len(sent)}) and its retries ({logged}) disagree")


def modal_pass(run, device, documents, directory, project):
    """M3: P12QA.testModalMenus, a second launch of the installed app with the modal fixture
    (YEBISU_P12_QA=modal). Settings and Find are opened and closed over the real OS menu; the oracle
    (`validate_modal`) judges the menu's listing, the app's receiver and the scope before and after.
    The first launch's files were copied out already; the second launch starts from none."""
    for name in ("p0-smoke.jsonl", "p4-peer.jsonl"):
        (documents / name).unlink(missing_ok=True)
    modal = directory / "modal"
    modal.mkdir()
    result_path = directory / "modal.xcresult"
    try:
        tested = run("xctest-modal", ["xcodebuild", "test", "-project", str(project / "P12Oracle.xcodeproj"),
            "-scheme", "P12Oracle", "-destination", "id=" + device, "-derivedDataPath", str(directory / "xcode-derived"),
            "-resultBundlePath", str(result_path), "CODE_SIGNING_ALLOWED=NO",
            "-only-testing:P12Oracle/P12QA/testModalMenus"], guarded=True, check=False, env=xctest_env())
    finally:
        terminate(device)
    resends = resend_budget.record("p12-check-modal", tested.stdout)
    for source, target in [("p0-smoke.jsonl", "app.jsonl"), ("p4-peer.jsonl", "peer.jsonl")]:
        if (documents / source).exists():
            shutil.copyfile(documents / source, modal / target)
    export = modal / "attachments"
    run("attachments-modal", ["xcrun", "xcresulttool", "export", "attachments", "--path", str(result_path), "--output-path", str(export)])
    shots, ui = set(), None
    for test in json.loads((export / "manifest.json").read_text()):
        for attachment in test["attachments"]:
            name = attachment["suggestedHumanReadableName"]
            data = (export / attachment["exportedFileName"]).read_bytes()
            if name.startswith("p12-ui-events"):
                ui = json.loads(data)
            shots.update(oracle.modal_screenshot_names(name, data))
    tested.check_returncode()
    oracle.require(ui is not None, "modal XCTest UI event attachment missing")
    detail = oracle.validate_modal(live_jsonl.read_records(modal / "app.jsonl"), live_jsonl.read_records(modal / "peer.jsonl"), ui, shots)
    require_logged(resends, detail["retries"], "modal")
    return {"status": "pass", **detail, "resends": len(resends)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if platform.system() != "Darwin":
        raise SystemExit("Exclusive Mac lease required; no Linux Rust build")
    directory = args.output.resolve()
    # Hosted runners own the checkout; local execution still uses leased .git namespaces.
    namespace = ROOT / ("target" if os.environ.get("GITHUB_ACTIONS") == "true" else ".git")
    for variable in ("CARGO_TARGET_DIR", "TMPDIR"):
        path = Path(os.environ.get(variable, "/")).resolve()
        if not path.is_relative_to(namespace) or not path.is_dir():
            raise SystemExit(f"{variable} must be an existing checkout-owned .git directory")
    if not directory.is_relative_to(namespace):
        raise SystemExit("--output must be a fresh checkout-owned .git directory")
    directory.mkdir(parents=True, exist_ok=False)
    os.environ["YEBISU_P12_BUILD_MESSAGES"] = str(directory / "bundle-compiler.jsonl")
    run = command_runner(directory)

    head = run("head", ["git", "rev-parse", "HEAD"]).stdout.strip()
    run("xcode-version", ["xcodebuild", "-version"])
    run("devices", ["xcrun", "simctl", "list", "--json", "devices", "available"])
    bundle = run("bundle", ["bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu"], guarded=True)
    device = run("boot", ["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"']).stdout.strip().splitlines()[-1].split()[0]
    app = Path(bundle.stdout.strip().splitlines()[-1]).resolve()
    compiler = [json.loads(line) for line in (directory / "bundle-compiler.jsonl").read_text().splitlines() if line.startswith("{")]
    artifacts = [m for m in compiler if m.get("reason") == "compiler-artifact" and m.get("executable")
                 and m["target"]["name"] == "yebisu" and "bin" in m["target"]["kind"]]
    oracle.require(len(artifacts) == 1, "one compiler app artifact required")
    artifact = artifacts[0]
    executable = Path(artifact["executable"]).resolve()
    oracle.require(executable.is_relative_to(Path(os.environ["CARGO_TARGET_DIR"]).resolve()), "foreign executable")
    oracle.require(Path(artifact["manifest_path"]).resolve() == ROOT / "crates/yebisu/Cargo.toml", "foreign manifest")
    oracle.require(Path(artifact["target"]["src_path"]).resolve() == ROOT / "crates/yebisu/src/main.rs", "foreign app source")
    oracle.require("aarch64-apple-ios-sim" in executable.parts, "wrong native target")
    run("install", ["xcrun", "simctl", "install", device, str(app)])
    installed = Path(run("installed-app", ["xcrun", "simctl", "get_app_container", device, "com.shin1ohno.yebisu", "app"]).stdout.strip())
    bindings = {}
    uuids = []
    for name, binary in (("compiler", executable), ("bundle", app / "yebisu"), ("installed", installed / "yebisu")):
        uuid = run(name + "-uuid", ["dwarfdump", "--uuid", str(binary)]).stdout
        identifiers = [line.split()[1] for line in uuid.splitlines() if line.startswith("UUID:")]
        oracle.require(bool(identifiers), "Mach-O UUID missing")
        uuids.append(identifiers)
        bindings[name] = dict(path=str(binary), sha256=hashlib.sha256(binary.read_bytes()).hexdigest(), uuid=identifiers)
    oracle.require(uuids[0] == uuids[1] == uuids[2], "compiler/bundle/installed UUID mismatch")
    oracle.require(bindings["bundle"]["sha256"] == bindings["installed"]["sha256"], "installed app hash mismatch")
    bindings.update(head=head, artifact=artifact, manifest_sha256=hashlib.sha256((ROOT / "crates/yebisu/Cargo.toml").read_bytes()).hexdigest(),
                    source_sha256=hashlib.sha256((ROOT / "crates/yebisu/src/main.rs").read_bytes()).hexdigest())
    (directory / "app-binding.json").write_text(json.dumps(bindings, indent=2) + "\n")
    container = Path(run("container", ["xcrun", "simctl", "get_app_container", device, "com.shin1ohno.yebisu", "data"]).stdout.strip())
    documents = container / "Documents"
    documents.mkdir(exist_ok=True)
    terminate(device)  # an earlier run's app may still write the peer log reset here
    # Preserve previous QA log before starting a new, unambiguous peer stream.
    peer = documents / "p4-peer.jsonl"
    if peer.exists():
        shutil.copyfile(peer, directory / "prior-peer.jsonl")
    peer.write_text("")
    project = directory / "project"
    shutil.copytree(ROOT / "scripts/ios/p12-qa", project)
    # P12QA finds the fixture controls and reads qa.state with SmokeQA's QA layer helper, and bounds the same idle wait.
    shutil.copyfile(ROOT / "scripts/ios/smoke-qa/Tests/QAAx.swift", project / "Tests/QAAx.swift")
    shutil.copyfile(ROOT / "scripts/ios/smoke-qa/Tests/QAIdleGuard.swift", project / "Tests/QAIdleGuard.swift")
    run("xcodegen", ["xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project)])
    # Class D (issue #142 stage 4): a new Simulator can be missing from xcodebuild's list for a while.
    sim_ready.wait_for_destination(project / "P12Oracle.xcodeproj", "P12Oracle", device)
    result_path = directory / "result.xcresult"
    derived = directory / "xcode-derived"
    fault = os.environ.get("P12_QA_FAULT", "")
    oracle.require(oracle.valid_fault(fault), "P12_QA_FAULT must be drop-tap:<step>, or skip-swipe, drop-open, drop-pick, "
                   f"drop-pick-twice or offset-pick:<case>, short-drag, or no-pid or no-pid-no-state:launch items, got {fault!r}")
    expected = oracle.expected_failure(fault)
    try:
        tested = run("xctest", ["xcodebuild", "test", "-project", str(project / "P12Oracle.xcodeproj"),
            "-scheme", "P12Oracle", "-destination", "id=" + device, "-derivedDataPath", str(derived),
            "-resultBundlePath", str(result_path), "CODE_SIGNING_ALLOWED=NO",
            "-only-testing:P12Oracle/P12QA/testInstalledTerminalMenu",
            "-only-testing:P12Oracle/P12MenuBarGeometryTests",
            "-only-testing:P12Oracle/P12RevealGestureTests"], guarded=True, check=False,
            env=xctest_env(fault))
    finally:
        terminate(device)
    # Issue #142 stage 4: this check's proven resends for the job's budget, also when XCTest
    # failed: before the export, which fails without a result bundle.
    resends = resend_budget.record("p12-check", tested.stdout)
    # Collect receiving evidence even on XCTest failure; never replace it with a model. The app
    # has stopped, so neither file is still being written; P12QA's Finish step already waited in
    # qa.state until the FIFO fence reached the peer (before S5 this polled the live file 5 s).
    for source, target in [("p0-smoke.jsonl", "app.jsonl"), ("p4-peer.jsonl", "peer.jsonl")]:
        if (documents / source).exists():
            shutil.copyfile(documents / source, directory / target)
    export = directory / "attachments"
    run("attachments", ["xcrun", "xcresulttool", "export", "attachments", "--path", str(result_path), "--output-path", str(export)])
    screenshots, ui = set(), None
    for test in json.loads((export / "manifest.json").read_text()):
        for attachment in test["attachments"]:
            name = attachment["suggestedHumanReadableName"]
            data = (export / attachment["exportedFileName"]).read_bytes()
            if name.startswith("p12-ui-events"):
                ui = json.loads(data)
            screenshots.update(oracle.screenshot_names(name, data))
    if expected:
        negative_control(directory, fault, tested, ui, screenshots, dict(head=head, device=device, fault=fault))
        return
    tested.check_returncode()
    oracle.require(ui is not None, "actual XCTest UI event attachment missing")
    records = live_jsonl.read_records(directory / "app.jsonl")
    messages = live_jsonl.read_records(directory / "peer.jsonl")
    verdict = oracle.validate(records, messages, ui, screenshots)
    oracle.validate_faults(fault, ui)
    if fault:
        verdict["p11_p13_modal_integration"] = "not run: a fault is injected into the main test"
    else:
        verdict["p11_p13_modal_integration"] = modal_pass(run, device, documents, directory, project)
    require_logged(resends, verdict["retries"], "main")
    modal = verdict["p11_p13_modal_integration"]
    modal_resends = modal["resends"] if isinstance(modal, dict) else 0
    verdict.update(head=head, device=device, screenshot_count=len(screenshots), fault=fault,
                   resends=len(resends) + modal_resends, main_resends=len(resends), modal_resends=modal_resends,
                   heartbeat_gaps=live_jsonl.heartbeat_gaps(records))
    (directory / "verdict.json").write_text(json.dumps(verdict, indent=2) + "\n")
    print(json.dumps(verdict), flush=True)


if __name__ == "__main__":
    main()
