"""Report when xcodebuild lists a Simulator, and send `xcodebuild test` once more when it could not
find the device (issue #142 stage 4, class D) or its test runner never got to a test (classes R and R2).

`xcodebuild test -destination id=<udid>` can fail with "Unable to find a device matching the provided
destination specifier" (class D) for a Simulator created moments before [unproven: xcodebuild's list
lags behind simctl]. On this project's Mac a just-booted device is missing from
`xcodebuild -showdestinations` for 39-64 s while `xcodebuild test` already runs on it (issue #142
PR-4), so the listing is a report, not a gate (owner decision, 2026-11-25): every hosted check calls
`wait_for_destination` right before its `xcodebuild test`, which logs `SIM READY` or `SIM NOT LISTED`
and never fails, and runs it through `run_test`. That sends the same `xcodebuild test` once more only
when no test ran and either the device was not found (`destination-retry`) or, since the owner decision
of 2026-12-24, XCTest's runner stopped answering (class R) or was refused as still installing (class
R2) (`runner-retry`). The resend is a `QA-RESEND` line, counted in the job's budget (resend_budget.py);
a second miss, of any class, is the check's failure. It never boots, erases or deletes a Simulator.
"""
import json
from pathlib import Path
import re
import subprocess
import time

LIMIT = 60.0
POLL = 3.0
MISSING = "Unable to find a device matching the provided destination specifier"
# Why xcodebuild's own report says that the test runner never got to a test, by class.
RUNNER_NEVER_STARTED = {
    "R": re.compile(r"The test runner crashed while preparing to run tests: \S+ at "
                    r"-\[XCTWaiter\(StallHandling\) handleStalledWait:\]"),
    "R2": re.compile(r"Failed to install or launch the test runner\..*\.xctrunner\" is installing or uninstalling, "
                     r"and cannot be launched"),
}


def listed(output, udid):
    """Whether xcodebuild -showdestinations output names the device `udid`."""
    return any(f"id:{udid}" in line for line in output.splitlines())


def wait_for_destination(project, scheme, udid, limit=LIMIT, poll=POLL, run=subprocess.run, clock=time.monotonic,
                         sleep=time.sleep):
    """Seconds until `xcodebuild -showdestinations -project <project> -scheme <scheme>` named `udid`, or None.

    Prints `SIM READY <udid> after <s> s (<n> listings)`, or `SIM NOT LISTED <udid> after <s> s (<n> listings);
    last listing exit <code>: <tail>` once `limit` seconds passed. A report only: it never fails."""
    start = clock()
    listings = 0
    while True:
        listings += 1
        result = run(["xcodebuild", "-showdestinations", "-project", str(Path(project)), "-scheme", scheme],
                     capture_output=True, text=True)
        waited = clock() - start
        if listed(result.stdout or "", udid):
            print(f"SIM READY {udid} after {waited:.1f} s ({listings} listings)", flush=True)
            return waited
        if waited >= limit:
            last = " ".join(((result.stdout or "") + (result.stderr or "")).split())[-400:]
            print(f"SIM NOT LISTED {udid} after {waited:.1f} s ({listings} listings); last listing exit "
                  f"{result.returncode}: {last}", flush=True)
            return None
        sleep(poll)


def ran_a_test(output):
    """Whether an `xcodebuild test` output shows that a test suite or case began (lower case: parallel testing)."""
    return re.search(r"^Test ([Ss]uite|[Cc]ase) '", output or "", re.M) is not None


def destination_missing(output):
    """Whether an `xcodebuild test` output says it found no device and ran no test."""
    return MISSING in (output or "") and not ran_a_test(output)


def runner_never_started(output):
    """The class (R or R2) of an `xcodebuild test` output whose test runner never got to a test, or None."""
    if ran_a_test(output):
        return None
    return next((name for name, seen in RUNNER_NEVER_STARTED.items() if seen.search(output or "")), None)


def option(command, name):
    """The word after `name` in an xcodebuild command, or None."""
    words = [str(word) for word in command]
    return words[words.index(name) + 1] if name in words[:-1] else None


def destination(command):
    """The UDID of `-destination id=<udid>` in an xcodebuild command, or None."""
    value = option(command, "-destination")
    return value[3:] if value and value.startswith("id=") else None


def keep_first_result(command, output):
    """Keeps the evidence of a first `xcodebuild test`: its output as `first-<name>.log` and its result bundle as
    `first-<name>.xcresult`, next to the -resultBundlePath, which xcodebuild refuses to write to while it exists."""
    bundle = Path(option(command, "-resultBundlePath") or "")
    if not bundle.name:
        return
    if bundle.exists():
        bundle.rename(bundle.with_name("first-" + bundle.name))
    if bundle.parent.is_dir():
        bundle.with_name(f"first-{bundle.stem}.log").write_text(output)


def run_test(command, runner, wait=wait_for_destination):
    """`runner()`'s result (a CompletedProcess with text output) for the `xcodebuild test` `command`.

    When the run failed with no device found or a test runner that never got to a test, and no test ran, waits
    for the listing once more (a report), prints a `QA-RESEND` line (`destination-retry` or `runner-retry`),
    runs `runner()` once more and returns that result with the line in front of its stdout, so the check's
    resend record counts it. Anything else is returned unchanged; a second miss is the caller's failure."""
    result = runner()
    output = (result.stdout or "") + "\n" + (result.stderr or "")
    if result.returncode == 0:
        return result
    if destination_missing(output):
        kind, why = "destination-retry", f"found no device ({MISSING})"
    elif found := runner_never_started(output):
        kind, why = "runner-retry", f"had a test runner that never got to a test (class {found})"
    else:
        return result
    udid = destination(command) or "?"
    wait(option(command, "-project") or "", option(command, "-scheme") or "", udid)
    keep_first_result(command, output)
    record = {"kind": kind, "id": udid, "time": time.time(),
              "reason": f"xcodebuild test {why} and ran no test; sending it once more"}
    line = "QA-RESEND " + json.dumps(record, sort_keys=True)
    print(line, flush=True)
    again = runner()
    again.stdout = line + "\n" + (again.stdout or "")
    return again
