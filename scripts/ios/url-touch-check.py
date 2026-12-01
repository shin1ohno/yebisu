#!/usr/bin/env python3
"""Option B Simulator acceptance: touch and hold a link, then Open in Browser.

Builds the Simulator app, installs it on HERDR_IOS_SIMULATOR, builds the SmokeOracle tests
once and runs each of TESTS on its own (test-without-building), so every named method must
execute and pass; a selection that runs no test fails. After each test the app is stopped
before its files are read (sh1-153-check.py), and the receiving side is judged:

  * the private peer's log (Documents/p4-peer.jsonl): the XCTest brackets every action with
    typed FIFO markers `qs<n>q` ... `qe<n>q`; segment 0 must hold exactly the positive-control
    text `ok`, segments 50 and up only wheel input (an outside scroll), every other segment
    nothing at all. Missing, unmatched, nested or duplicated markers fail.
  * the app's own log (Documents/p0-smoke.jsonl): the `url-open` receipts (host, bytes and
    SHA-256 of the exact address handed to UIKit) must be the test's expected addresses, in
    order, once each; for a touch test the card's `opened` receipts must match them.

Prints one URLTOUCH line per test, writes summary.json into the output directory and exits 1
when any test fails. Simulator touches do not prove a physical finger, IME, pointer or Stage
Manager (AGENTS.md): those stay the owner's iPad and Designed-for-iPad checks.

  url-touch-check.py [--out DIR] [--only NAME ...] [--skip-build]
"""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
BUNDLE_ID = "com.shin1ohno.yebisu"

PLAIN = "https://example.com/l66?q=plain"
OSC8 = "https://example.com/l66/osc8"
WRAPPED = "https://example.com/l66/wrapped/0123456789abcdef"
EDGE = "https://example.com/l66/edge"
CORE_PLAIN = "https://example.com/l66/core-plain"
CORE_OSC8 = "https://example.com/l66/core-osc8"
CORE_WRAPPED = "https://example.com/l66/core-wrapped/"  # then `x` to the pane's width twice

# name -> (expected opens, FIFO markers that must be present, card opens counted)
TESTS = {
    "testUrlTouchHerdr1": ([PLAIN, OSC8, WRAPPED], {0, 1, 2, 3, 4, 5}, True),
    "testUrlTouchHerdr2": ([CORE_PLAIN, CORE_OSC8, CORE_WRAPPED], set(), True),
    "testUrlTouchCancelAndScroll": ([], {21, 22, 51}, True),
    "testUrlTouchSelectionAndNativeMenu": ([], {31}, True),
    "testUrlTouchStaleContext": ([], set(), True),
    "testUrlTouchLayout": ([], set(), True),
    "testUrlCommandTapHerdr1": ([PLAIN, EDGE, WRAPPED, OSC8], set(), False),
    "testUrlCommandTapHerdr2": ([CORE_PLAIN, CORE_OSC8, CORE_WRAPPED], set(), False),
    "testUrlCommandUnderlineShot": ([], set(), False),
}
SCROLL_MARKERS = 50
KEYBOARDS = ("en_US@sw=QWERTY;hw=Automatic",)
MARKER = re.compile(r"q([se])(\d+)q")


def digest(url):
    return hashlib.sha256(url.encode()).hexdigest()


def passed(stdout, name):
    """Whether xcodebuild's log shows test `name` executed and passed (not merely selected)."""
    return re.search(r"Test [Cc]ase '-\[SmokeOracle\.SmokeQA %s\]' passed" % re.escape(name), stdout) is not None


def executed(stdout, name):
    return re.search(r"Test [Cc]ase '-\[SmokeOracle\.SmokeQA %s\]' (passed|failed)" % re.escape(name), stdout) is not None


def tokens(records):
    """The peer's terminal input in order: ('c', char) for typed text, ('e', kind, body) for any
    other input event. Records are serde's externally tagged ClientMessage."""
    found = []
    for record in records:
        if not isinstance(record, dict) or len(record) != 1:
            continue
        (tag, body), = record.items()
        if tag != "ClientShellPaneInput":
            continue
        if not isinstance(body, dict) or not isinstance(body.get("events"), list):
            raise ValueError(f"malformed pane input record: {json.dumps(record)[:200]}")
        for event in body["events"]:
            if isinstance(event, dict) and len(event) == 1 and isinstance(event.get("TextCommit"), str):
                found.extend(("c", ch) for ch in event["TextCommit"])
            elif isinstance(event, dict) and len(event) == 1:
                (kind, value), = event.items()
                found.append(("e", kind, value))
            else:
                found.append(("e", "unknown", event))
    return found


def segments(stream):
    """{n: [items between qs<n>q and qe<n>q]}; markers are read from the typed characters."""
    text = "".join(item[1] if item[0] == "c" else "\0" for item in stream)
    found, open_at = {}, None
    for match in MARKER.finditer(text):
        side, n = match.group(1), int(match.group(2))
        if side == "s":
            if open_at is not None:
                raise ValueError(f"marker qs{n}q inside segment {open_at[0]}")
            if n in found:
                raise ValueError(f"segment {n} twice")
            open_at = (n, match.end())
        else:
            if open_at is None or open_at[0] != n:
                raise ValueError(f"unmatched marker qe{n}q")
            found[n] = stream[open_at[1]:match.start()]
            open_at = None
    if open_at is not None:
        raise ValueError(f"segment {open_at[0]} never ended")
    return found


def check_peer(records, required):
    """Raises ValueError unless every required segment holds only what it may."""
    found = segments(tokens(records))
    missing = sorted(set(required) - set(found))
    if missing:
        raise ValueError(f"FIFO segments missing: {missing}")
    for n, items in sorted(found.items()):
        typed = "".join(item[1] for item in items if item[0] == "c")
        events = [item for item in items if item[0] == "e"]
        if n == 0:
            if typed != "ok" or events:
                raise ValueError(f"positive control segment 0 holds {typed!r} {events}")
        elif n >= SCROLL_MARKERS:
            if typed or not events or any(item[1] != "Mouse" for item in events):
                raise ValueError(f"scroll segment {n} holds {typed!r} {events[:5]}")
        elif typed or events:
            raise ValueError(f"segment {n} sent the terminal {typed!r} {events[:5]}")
    return found


def check_app(records, expected, card):
    """Raises ValueError unless the url-open receipts are exactly `expected`, in order, and,
    for a touch test, the card's own `opened` receipts count the same opens."""
    opens = [r for r in records if isinstance(r, dict) and r.get("kind") == "url-open"]
    if len(opens) != len(expected):
        raise ValueError(f"{len(opens)} url-open receipts, expected {len(expected)}: {opens}")
    for got, want in zip(opens, expected):
        if want == CORE_WRAPPED:
            if got.get("host") != "example.com" or not isinstance(got.get("bytes"), int) or got["bytes"] <= len(want):
                raise ValueError(f"core wrapped open {got}")
        elif got.get("sha256") != digest(want) or got.get("bytes") != len(want.encode()):
            raise ValueError(f"opened {got}, expected {want}")
    if card:
        opened = [r for r in records if isinstance(r, dict) and r.get("kind") == "url-card" and r.get("event") == "opened"]
        if len(opened) != len(expected):
            raise ValueError(f"{len(opened)} card opens for {len(expected)} url-open receipts")
    return opens


def _load(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(*args, **kwargs):
    print("URLTOUCH COMMAND", list(args), flush=True)
    result = subprocess.run(args, text=True, capture_output=True, **kwargs)
    print(result.stdout[-20000:], flush=True)
    print(result.stderr[-5000:], flush=True)
    return result


def terminate(device):
    result = subprocess.run(["xcrun", "simctl", "terminate", device, BUNDLE_ID], text=True, capture_output=True)
    if result.returncode not in (0, 3):
        raise RuntimeError("could not terminate the app before reading its files (simctl exit %d)" % result.returncode)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--only", nargs="*")
    parser.add_argument("--skip-build", action="store_true")
    options = parser.parse_args(argv)
    live_jsonl = _load("live_jsonl")
    sim_ready = _load("sim_ready")
    out = options.out or ROOT / "target/ios-url-touch" / time.strftime("%Y%m%d-%H%M%S")
    out.mkdir(parents=True, exist_ok=True)
    names = options.only or list(TESTS)
    unknown = [n for n in names if n not in TESTS]
    if unknown:
        raise SystemExit(f"unknown tests {unknown}")
    device = subprocess.check_output(["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"'],
                                     cwd=ROOT, text=True).split()[0]
    # The FIFO markers are typed keys: an input source such as Japanese Romaji would turn
    # `qe` into kana (observed on this Simulator, run-2), so only US English is offered.
    for key, kind, value in (("AppleKeyboards", "-array", KEYBOARDS), ("AppleKeyboardsExpanded", "-int", "1")):
        values = [value] if isinstance(value, str) else list(value)
        run("xcrun", "simctl", "spawn", device, "defaults", "write", "-g", key, kind, *values).check_returncode()
    project = ROOT / "scripts/ios/smoke-qa"
    derived = ROOT / "target/ios-smoke/build"
    if not options.skip_build:
        bundle = run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu", cwd=ROOT)
        bundle.check_returncode()
        run("xcrun", "simctl", "install", device, bundle.stdout.strip().splitlines()[-1]).check_returncode()
        run("xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project)).check_returncode()
        sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
        run("xcodebuild", "build-for-testing", "-project", str(project / "SmokeOracle.xcodeproj"), "-scheme",
            "SmokeOracle", "-destination", "id=" + device, "-derivedDataPath", str(derived),
            "CODE_SIGNING_ALLOWED=NO").check_returncode()
    summary, failed = {}, False
    for name in names:
        expected, markers, card = TESTS[name]
        directory = out / name
        directory.mkdir(exist_ok=True)
        terminate(device)
        container = Path(subprocess.check_output(["xcrun", "simctl", "get_app_container", device, BUNDLE_ID, "data"],
                                                 text=True).strip())
        for stale in ("p4-peer.jsonl", "p0-smoke.jsonl"):
            (container / "Documents" / stale).unlink(missing_ok=True)
        result = directory / "result.xcresult"
        shutil.rmtree(result, ignore_errors=True)
        try:
            tested = run("xcodebuild", "test-without-building", "-project", str(project / "SmokeOracle.xcodeproj"),
                         "-scheme", "SmokeOracle", "-destination", "id=" + device, "-derivedDataPath", str(derived),
                         "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO",
                         "-only-testing:SmokeOracle/SmokeQA/" + name)
        finally:
            terminate(device)
        (directory / "xcodebuild.log").write_text(tested.stdout + tested.stderr)
        verdict = {"executed": executed(tested.stdout, name), "passed": passed(tested.stdout, name)}
        for source, target in (("p0-smoke.jsonl", "app.jsonl"), ("p4-peer.jsonl", "peer.jsonl")):
            path = container / "Documents" / source
            if path.exists():
                shutil.copyfile(path, directory / target)
        try:
            app = live_jsonl.read_records(directory / "app.jsonl") if (directory / "app.jsonl").exists() else []
            peer = live_jsonl.read_records(directory / "peer.jsonl") if (directory / "peer.jsonl").exists() else []
            verdict["opens"] = len(check_app(app, expected, card))
            verdict["segments"] = sorted(check_peer(peer, markers)) if markers else []
            verdict["receivers"] = "ok"
        except (ValueError, OSError, json.JSONDecodeError) as error:
            verdict["receivers"] = f"FAIL: {error}"
        export = directory / "attachments"
        shutil.rmtree(export, ignore_errors=True)
        run("xcrun", "xcresulttool", "export", "attachments", "--path", str(result), "--output-path", str(export))
        ok = verdict["executed"] and verdict["passed"] and verdict["receivers"] == "ok"
        failed |= not ok
        summary[name] = verdict
        print("URLTOUCH", name, "PASS" if ok else "FAIL", json.dumps(verdict), flush=True)
    (out / "summary.json").write_text(json.dumps(summary, indent=2, sort_keys=True))
    print("URLTOUCH evidence", out, flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
