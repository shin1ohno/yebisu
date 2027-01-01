#!/usr/bin/env python3
"""Run the guided device session in the iPad Simulator and say whether it works under the real UIKit.

    just ios-session        (CI: dispatch ci.yml with scope=session)

Builds yebisu with the session (feature device-check, as `just ipad-session` does) for the Simulator, installs it
on a Simulator of its own, runs SmokeQA/testDeviceSession through every gesture of the shipped catalog, stops the
app, and only then copies what it left: the session's events.jsonl and results.json, the logs and a picture of
every step. session_oracle.py compares the test's steps with the session's record and answers one question a line.

The result is about the session's own machinery. Simulator results prove nothing about a real input method or a
real hardware keyboard, and no item of the device checks changes its state because of this run: ingest.py has to
refuse what the session wrote, which is one of the questions.

Everything is in target/ios-device-session/<time>/ (or --out): verdict.txt and verdict.json, session/, steps/ with
the pictures and steps.json, log/, crash-reports/, xctest.stdout and result.xcresult.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

import app_stderr
import crash_reports
import device_session
import resend_budget
import session_oracle
import sim_ready

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
APP = "com.shin1ohno.yebisu"
TEST = "SmokeOracle/SmokeQA/testDeviceSession"
# When this run has to be over, in seconds since 1970. The job sets it, so that the evidence is out before its limit.
DEADLINE = "DEVICE_SESSION_DEADLINE"
# Without a job.
MINUTES = 30
# Kept back for what comes after the test: the end of xcodebuild, the copies, the verdict and the Simulator's end.
AFTER = 180


def module(name, file):
    """A script whose name is no module name."""
    spec = importlib.util.spec_from_file_location(name, HERE / file)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


ci_smoke = module("ci_smoke", "ci-smoke.py")
input_mode = module("input_mode_check", "input-mode-check.py")


def say(*words):
    print("DEVICE SESSION", *words, flush=True)


def run(*command, **options):
    say("command", list(command))
    return subprocess.run(command, cwd=ROOT, text=True, check=True, **options)


def output(*command):
    return run(*command, stdout=subprocess.PIPE).stdout.strip()


def commit():
    """The commit the build tells its results, as device.sh --session gives it."""
    changed = output("git", "status", "--porcelain")
    return output("git", "rev-parse", "--verify", "HEAD") + ("-dirty" if changed else "")


def build(built, left):
    """The app with the session in it. Without the time to test it, it is not worth a build."""
    bundle = run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu",
                 "--no-default-features", "--features", "device-check", stdout=subprocess.PIPE,
                 env={**os.environ, "YEBISU_COMMIT": built}, timeout=left())
    return bundle.stdout.strip().splitlines()[-1]


def simulator():
    """A new Simulator, so that no saved host, setting or session of somebody else is in it."""
    listing = json.loads(output("xcrun", "simctl", "list", "--json", "devices", "available"))["devices"]
    device_type, runtime = ci_smoke.select_template(listing)
    device = output("xcrun", "simctl", "create", "yebisu device session", device_type, runtime)
    say("simulator", device, runtime)
    return device


def install(device, app):
    """Boots the Simulator, gives it a Japanese input source beside English, and installs the app."""
    run("bash", "-c", 'source scripts/ios/lib.sh; ios_sim_boot "$1" >/dev/null', "boot", device)
    run("xcrun", "simctl", "spawn", device, "defaults", "write", "-g", "AppleKeyboards", "-array", *input_mode.KEYBOARDS)
    run("xcrun", "simctl", "spawn", device, "defaults", "write", "-g", "AppleKeyboardsExpanded", "-int", "1")
    # Its keyboard had started without them: in run 53139560115 no Control-Space brought Japanese.
    run("xcrun", "simctl", "shutdown", device)
    run("bash", "-c", 'source scripts/ios/lib.sh; ios_sim_boot "$1" >/dev/null', "boot", device)
    started = time.monotonic()
    run("xcrun", "simctl", "install", device, app)
    say(f"installed after {time.monotonic() - started:.0f} s")
    return Path(output("xcrun", "simctl", "get_app_container", device, APP, "data"))


def test_command(project, device, result):
    return ["xcodebuild", "test", "-project", str(project / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle",
            "-destination", "id=" + device, "-derivedDataPath", str(ROOT / "target/ios-smoke/build"),
            "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO", "-only-testing:" + TEST]


def test(device, out, left):
    """Runs the XCUITest as long as there is time, and returns its exit status and output."""
    project = HERE / "smoke-qa"
    run("xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project))
    sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
    command = test_command(project, device, out / "result.xcresult")

    def once():
        limit = max(60, left() - AFTER)
        # Building the test and starting its runner take a while; after this the test walks through the rest.
        os.environ["TEST_RUNNER_DEVICE_SESSION_SECONDS"] = str(int(max(30, limit - 180)))
        say(f"test for at most {limit:.0f} s")
        code, stdout, stderr, stopped = input_mode.run_test(command, ROOT, limit)
        if stopped:
            say(f"test stopped after {stopped['after_s']} s: no time left")
        return subprocess.CompletedProcess(command, code, stdout, stderr)

    done = sim_ready.run_test(command, once)
    (out / "xctest.stdout").write_text(done.stdout)
    (out / "xctest.stderr").write_text(done.stderr)
    resend_budget.record("session-check", done.stdout)
    return done


def stop(device, out):
    """A last picture, then the end of the app: nothing of it is read while it may still write."""
    subprocess.run(["xcrun", "simctl", "io", device, "screenshot", str(out / "last.png")], capture_output=True)
    ended = subprocess.run(["xcrun", "simctl", "terminate", device, APP], text=True, capture_output=True)
    # 3: nothing to terminate.
    if ended.returncode not in (0, 3):
        raise RuntimeError(f"could not terminate the app before reading its files (simctl exit {ended.returncode})")


def pictures(out):
    """The test's pictures by the name of their step, and its steps as it kept them."""
    bundle, export, steps = out / "result.xcresult", out / "attachments", out / "steps"
    subprocess.run(["xcrun", "xcresulttool", "export", "attachments", "--path", str(bundle), "--output-path", str(export)],
                   capture_output=True)
    manifest = export / "manifest.json"
    steps.mkdir(exist_ok=True)
    for case in json.loads(manifest.read_text()) if manifest.is_file() else []:
        for item in case["attachments"]:
            name = item["suggestedHumanReadableName"].split("_0_")[0]
            if name.startswith("session-"):
                kept = name.removeprefix("session-") + Path(item["exportedFileName"]).suffix
                shutil.copyfile(export / item["exportedFileName"], steps / kept)
    shutil.rmtree(export, ignore_errors=True)
    # The attachment holds whole steps where a line of the output was cut.
    whole = next(iter(sorted(steps.glob("steps.*"))), None)
    return json.loads(whole.read_text()) if whole else None


def logs(container, out, started):
    """The diagnostics log with its rotated half, the app's stderr, its input receipts, and reports of a crash."""
    log = out / "log"
    log.mkdir(exist_ok=True)
    diagnostics = container / (ROOT / "crates/yebisu/src/log-location.txt").read_text().strip()
    for source in [*diagnostics.parent.glob("*"), container / "Documents" / app_stderr.NAME, container / "Documents/p2-setup.jsonl"]:
        if source.is_file():
            shutil.copyfile(source, log / source.name)
    copied = crash_reports.copy_since(started, out / "crash-reports")
    say("crash reports", len(copied), *copied)


def ingest(session):
    """Offers the results to the script that takes real ones in: (exit status, what it said, whether it wrote)."""
    kept = ROOT / "device-check/results"
    before = sorted(kept.glob("*")) if kept.is_dir() else []
    offered = subprocess.run([sys.executable, "scripts/device_check/ingest.py", str(session)], cwd=ROOT, text=True, capture_output=True)
    after = sorted(kept.glob("*")) if kept.is_dir() else []
    return offered.returncode, offered.stderr or offered.stdout, before != after


def evidence(container, out, steps, built):
    """What the judge needs, from the session's files and the test's steps."""
    found = session_oracle.Run(steps=steps, commit=built, catalog=session_oracle.catalog(ROOT))
    recorded = container / "Documents/device-check"
    sessions = device_session.collect(recorded, out / "session") if recorded.is_dir() else []
    found.sessions = len(sessions)
    if sessions:
        # The test makes one session; of several the newest is the one it ended with.
        last = sessions[-1]
        say("session", device_session.describe(last))
        found.events = session_oracle.events((last / device_session.EVENTS).read_text(encoding="utf-8"))
        if (last / device_session.RESULTS).is_file():
            found.results = json.loads((last / device_session.RESULTS).read_text(encoding="utf-8"))
            found.ingest = ingest(last)
    return found


def report(found, tested, out):
    """Prints and keeps the verdict; 0 when every question is answered with PASS and the test itself passed."""
    lines = session_oracle.verdict(found)
    text = ["How the claims ended (no evidence for any item):", *session_oracle.claims(found.results), "",
            *(f"SESSION {status}: {question} ({seen})" for question, status, seen in lines),
            f"SESSION {'PASS' if tested == 0 else 'FAIL'}: the XCUITest ended by itself without a failure (exit {tested})"]
    good = sum(status == "PASS" for _, status, _ in lines)
    passed = good == len(lines) and tested == 0
    text += ["", f"SESSION VERDICT: {good} of {len(lines)} questions PASS; the session "
             f"{'works' if passed else 'does not work yet'} under UIKit in the Simulator.", "SESSION SCOPE: " + session_oracle.SCOPE]
    (out / "verdict.txt").write_text("\n".join(text) + "\n", encoding="utf-8")
    (out / "verdict.json").write_text(json.dumps({
        "passed": passed, "xctest": tested, "commit": found.commit, "scope": session_oracle.SCOPE,
        "questions": [{"question": question, "status": status, "seen": seen} for question, status, seen in lines],
    }, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print("\n".join(text), flush=True)
    say("evidence", out)
    return 0 if passed else 1


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, help="where the evidence goes (default: target/ios-device-session/<time>)")
    options = parser.parse_args(arguments)
    started = time.time()
    deadline = float(os.environ.get(DEADLINE) or started + MINUTES * 60)
    out = (options.out or ROOT / "target/ios-device-session" / time.strftime("%Y%m%d-%H%M%S")).resolve()
    out.mkdir(parents=True)

    def left():
        return max(1.0, deadline - time.time())

    built = commit()
    app = build(built, left)
    say(f"built {built} after {time.time() - started:.0f} s; {left():.0f} s left")
    device = simulator()
    try:
        container = install(device, app)
        try:
            tested = test(device, out, left)
        finally:
            stop(device, out)
            logs(container, out, started)
        steps = pictures(out) or session_oracle.steps(tested.stdout)
        found = evidence(container, out, steps, built)
    finally:
        subprocess.run(["xcrun", "simctl", "shutdown", device], check=False)
        subprocess.run(["xcrun", "simctl", "delete", device], check=True)
        say("simulator deleted", device)
    return report(found, tested.returncode, out)


if __name__ == "__main__":
    sys.exit(main())
