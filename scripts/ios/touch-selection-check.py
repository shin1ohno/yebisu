#!/usr/bin/env python3
"""Finger drag selection (Option A): run testTouchSelectionMatrix and judge its receipts.

Builds the Simulator app, installs it on HERDR_IOS_SIMULATOR, runs the XCUITest
(SmokeQA+TouchSelection.swift), stops the app and only then reads Documents/p4-peer.jsonl.
The test prints one `TOUCH_CASE <name> <json>` line per case from qa.state: `selection` is the
production QA projection (handoff_view/touch_selection_qa.rs: owned, anchor, end, dragging,
bytes, sha256), `clipboard` the pasteboard read back after Copy, `copied` and `claimed` counters.
Pass needs every case: forward and reverse ranges that each copy exactly their own bytes (one
copy each, the same cells both ways), a one-cell hold, Select off, no peer input of any kind
before marker a (all selection happened there), and wheel input between markers a and b (the
pan after Select off scrolls). Writes summary.json into --out; exit 1 on any failure.
Simulator results do not prove physical finger, Pencil, trackpad or keyboard behavior.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

CASES = ("baseline", "forward", "forward-copy", "reverse", "reverse-copy", "hold", "select-off", "after-pan")
TEST = "testTouchSelectionMatrix"


def cases(stdout):
    """{name: record} from the test's TOUCH_CASE lines; a repeated or unparsable case is an error."""
    found, errors = {}, []
    for line in stdout.splitlines():
        if not line.startswith("TOUCH_CASE "):
            continue
        parts = line.split(" ", 2)
        if len(parts) != 3:
            errors.append("malformed: " + line[:80])
            continue
        try:
            record = json.loads(parts[2])
        except ValueError:
            errors.append("unparsable: " + parts[1])
            continue
        if parts[1] in found:
            errors.append("repeated: " + parts[1])
        found[parts[1]] = record
    return found, errors


def peer_events(record):
    """('mouse', kind, lines), ('text', text) or ('other', tag) per input event in one peer record
    (serde's externally tagged ClientMessage, as scroll-check.py reads it)."""
    if not isinstance(record, dict) or len(record) != 1:
        return []
    (tag, body), = record.items()
    if tag != "ClientShellPaneInput" or not isinstance(body, dict):
        return []
    found = []
    for event in body.get("events") or []:
        if isinstance(event, dict) and "TextCommit" in event:
            found.append(("text", event["TextCommit"]))
        elif isinstance(event, dict) and isinstance(event.get("Mouse"), dict):
            found.append(("mouse", event["Mouse"].get("kind"), event["Mouse"].get("lines")))
        elif isinstance(event, dict) and len(event) == 1:
            found.append(("other", next(iter(event))))
        else:
            found.append(("other", str(event)[:20]))
    return found


def segments(records):
    """Peer inputs before marker a, between a and b, and after b (None for a missing marker)."""
    flat = [item for record in records for item in peer_events(record)]
    try:
        a = flat.index(("text", "a"))
    except ValueError:
        return flat, None, None
    try:
        b = flat.index(("text", "b"), a + 1)
    except ValueError:
        return flat[:a], flat[a + 1:], None
    return flat[:a], flat[a + 1:b], flat[b + 1:]


def ran_nothing(stdout):
    """Whether xcodebuild reported success while executing no test at all."""
    return "Executed 0 tests" in stdout and "Test Case '" not in stdout


def _earlier(a, b):
    return (a[1], a[0]) < (b[1], b[0])


def _cell(value):
    return isinstance(value, list) and len(value) == 2 and all(isinstance(v, int) for v in value)


def verdicts(found, records):
    """{check: (ok, detail)} from the parsed cases and the peer's records."""
    result = {}
    missing = [name for name in CASES if name not in found]
    result["cases"] = (not missing, "missing %s" % missing if missing else "all %d cases" % len(CASES))

    def selection(name):
        record = found.get(name) or {}
        value = record.get("selection")
        return value if isinstance(value, dict) else {}

    for name, shape in (("forward", _earlier), ("reverse", lambda a, e: _earlier(e, a)),
                        ("hold", lambda a, e: a == e)):
        s = selection(name)
        anchor, end = s.get("anchor"), s.get("end")
        ok = (_cell(anchor) and _cell(end) and shape(anchor, end) and s.get("dragging") is False
              and s.get("owned") is False and isinstance(s.get("bytes"), int) and s.get("bytes") > 0
              and isinstance(s.get("sha256"), str) and len(s.get("sha256")) == 64)
        result[name] = (ok, "anchor %s end %s dragging %s owned %s bytes %s" % (
            anchor, end, s.get("dragging"), s.get("owned"), s.get("bytes")))
    for name in ("forward", "reverse"):
        s, copy = selection(name), found.get(name + "-copy") or {}
        clip = copy.get("clipboard") if isinstance(copy.get("clipboard"), dict) else {}
        before = (found.get(name) or {}).get("copied")
        ok = (bool(s) and clip.get("sha256") == s.get("sha256") and clip.get("bytes") == s.get("bytes")
              and isinstance(before, int) and copy.get("copied") == before + 1)
        result[name + "-copy"] = (ok, "pasteboard %s/%s against selection %s/%s, copies %s -> %s" % (
            clip.get("bytes"), (clip.get("sha256") or "")[:12], s.get("bytes"), (s.get("sha256") or "")[:12],
            before, copy.get("copied")))
    f, r = selection("forward"), selection("reverse")
    same = bool(f) and f.get("anchor") == r.get("end") and f.get("end") == r.get("anchor") and f.get("sha256") == r.get("sha256")
    result["both-ways"] = (same, "forward %s..%s reverse %s..%s" % (f.get("anchor"), f.get("end"), r.get("anchor"), r.get("end")))
    claims = [(found.get(n) or {}).get("claimed") for n in ("baseline", "forward", "reverse", "hold")]
    counted = all(isinstance(c, int) for c in claims) and all(b > a for a, b in zip(claims, claims[1:]))
    result["claims"] = (counted, "claimed counter %s" % claims)
    off = found.get("select-off") or {}
    result["select-off"] = (off.get("selecting") is False and not (off.get("selection") or {}).get("owned"),
                            "selecting %s" % off.get("selecting"))
    before, between, _ = segments(records)
    result["no-input-while-selecting"] = (between is not None and before == [],
                                          "%d inputs before marker a: %s" % (len(before), before[:5]))
    wheel = [item for item in (between or []) if item[0] == "mouse"]
    lines = sum(item[2] or 0 for item in wheel)
    result["scroll-after-select-off"] = (bool(wheel) and lines > 0,
                                         "%d wheel events, %d lines between markers a and b" % (len(wheel), lines))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--label", required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    os.chdir(root)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    print("TOUCH COMMAND bundle", flush=True)
    app = subprocess.run(["bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu"],
                         check=True, text=True, capture_output=True)
    print(app.stderr[-4000:], flush=True)
    app_path = app.stdout.strip().splitlines()[-1]
    resolved = subprocess.check_output(["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"'], text=True)
    device = resolved.split()[0]
    subprocess.run(["xcrun", "simctl", "terminate", device, "com.shin1ohno.yebisu"], text=True, capture_output=True)
    subprocess.run(["xcrun", "simctl", "install", device, app_path], check=True, text=True)
    container = Path(subprocess.check_output(["xcrun", "simctl", "get_app_container", device, "com.shin1ohno.yebisu", "data"], text=True).strip())
    peer = container / "Documents/p4-peer.jsonl"
    if peer.exists():
        peer.unlink()
    spec = root / "scripts/ios/smoke-qa"
    subprocess.run(["xcodegen", "generate", "--spec", str(spec / "project.yml"), "--project", str(spec)], check=True, text=True)
    result = out / "result.xcresult"
    if result.exists():
        shutil.rmtree(result)
    command = ["xcodebuild", "test", "-project", str(spec / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle",
               "-destination", "id=" + device, "-destination-timeout", "30",
               "-derivedDataPath", str(root / "target/ios-smoke/build"),
               "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO",
               "-only-testing:SmokeOracle/SmokeQA/" + TEST]
    test = subprocess.run(command, text=True, capture_output=True)
    if ran_nothing(test.stdout):
        # A setup failure, not a result: the runner started but enumerated no test.
        print("QA-RESEND no-test-retry: xcodebuild executed 0 tests; sending it once more", flush=True)
        shutil.rmtree(result, ignore_errors=True)
        test = subprocess.run(command, text=True, capture_output=True)
    (out / "xctest.stdout").write_text(test.stdout)
    (out / "xctest.stderr").write_text(test.stderr)
    print("TOUCH xcodebuild exit", test.returncode, flush=True)
    for line in test.stdout.splitlines():
        if line.startswith("TOUCH_CASE") or "error:" in line or "Test Case" in line:
            print(line, flush=True)
    # Stop the app before its files are read.
    subprocess.run(["xcrun", "simctl", "terminate", device, "com.shin1ohno.yebisu"], text=True, capture_output=True)
    records = []
    if peer.is_file():
        shutil.copyfile(peer, out / "p4-peer.jsonl")
        for line in peer.read_text().splitlines():
            try:
                records.append(json.loads(line))
            except ValueError:
                continue
    found, errors = cases(test.stdout)
    checked = verdicts(found, records)
    checked["xctest"] = (test.returncode == 0 and ("%s]' passed" % TEST) in test.stdout and not errors,
                         "exit %d, parse errors %s" % (test.returncode, errors))
    summary = {"label": args.label, "device": device, "records": len(records), "cases": found,
               "verdicts": {name: {"pass": ok, "detail": detail} for name, (ok, detail) in checked.items()}}
    (out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    for name, (ok, detail) in checked.items():
        print("TOUCH", args.label, name, "PASS" if ok else "FAIL", detail, flush=True)
    return 0 if all(ok for ok, _ in checked.values()) else 1


if __name__ == "__main__":
    sys.exit(main())
