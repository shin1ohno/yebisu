#!/usr/bin/env python3
"""Run the existing smoke check on a disposable, available iPad Simulator.

On the xcode-27 image a freshly booted Simulator blocks its first install for
several minutes after `simctl bootstatus` returns (issue #235: 3.5-8.9 min,
against 1.0-2.3 min on macos-26), and later installs on the same device take
seconds. So in GitHub Actions with --p9, a passing run hands the warm
Simulator to the next step, p12-ci.py, instead of letting P12 boot a second
one; p12-ci.py deletes it, and any failure deletes it here. Booting before the
build was tried and dropped: in run 45856917743 the build and the readiness
wait grew by about the time the install saved.

With --oldest it runs the same smoke check on the oldest installed runtime that
the app supports (MinimumOSVersion of Info.plist), so a launch that only works
on the newest iPadOS is seen before a release. That run has a limit of its own,
and says every minute which processes load the machine: twice it did not end, and
the job was cancelled without a log (runs 51772702143 and 53215829720).
"""
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import signal
import subprocess
import sys
import time

crash_spec = importlib.util.spec_from_file_location('crash_reports', Path(__file__).with_name('crash_reports.py'))
crash_reports = importlib.util.module_from_spec(crash_spec)
crash_spec.loader.exec_module(crash_reports)
ROOT = Path(__file__).resolve().parents[2]
# The UDID that a passing `ci-smoke.py --p9` leaves for p12-ci.py in the same job.
HANDOVER = ROOT / 'target' / 'ci-smoke-simulator.txt'
# Inside the uploaded simulator-smoke-evidence; its own directory for each of the job's two runs.
EVIDENCE = ROOT / 'target' / 'ios-smoke'
# The workflow stops the step after 20 minutes; what is left is for the evidence and the cleanup.
OLDEST_SECONDS = 14 * 60
REPORT_SECONDS = 60


def candidates_of(devices):
    """Every available iPad Pro 13-inch as (version, runtime, device type)."""
    candidates = []
    for runtime, entries in devices.items():
        if '.iOS-' not in runtime:
            continue
        suffix = runtime.split('.iOS-', 1)[1]
        if not all(part.isascii() and part.isdecimal() for part in suffix.split('-')):
            print(f'CI SMOKE skipping runtime={runtime}: non-numeric iOS version', flush=True)
            continue
        version = tuple(int(part) for part in suffix.split('-'))
        for entry in entries:
            if entry['isAvailable'] and entry['name'].startswith('iPad Pro 13-inch'):
                candidates.append((version, runtime, entry['deviceTypeIdentifier']))
    if not candidates:
        raise RuntimeError('No available iPad Pro 13-inch Simulator; inspect xcrun simctl list devices available')
    return candidates


def select_template(devices):
    _, runtime, device_type = max(candidates_of(devices))
    return device_type, runtime


def minimum_version():
    with (Path(__file__).with_name('Info.plist')).open('rb') as plist:
        return plistlib.load(plist)['MinimumOSVersion']


def padded(version):
    """26 and 26.0 are the same release."""
    return (tuple(version) + (0, 0, 0))[:3]


def select_oldest(devices, minimum):
    """The oldest supported runtime with an iPad, its device type, and whether it is `minimum` itself."""
    lowest = padded(int(part) for part in minimum.split('.'))
    supported = [entry for entry in candidates_of(devices) if padded(entry[0]) >= lowest]
    if not supported:
        raise RuntimeError(f'No available iPad Pro 13-inch Simulator on iOS {minimum} or later')
    version = min(entry[0] for entry in supported)
    _, runtime, device_type = max(entry for entry in supported if entry[0] == version)
    return device_type, runtime, padded(version) == lowest


def smoke_runtimes(devices, minimum):
    """The runtimes the app must launch on: the oldest supported and the newest installed."""
    oldest, newest = select_oldest(devices, minimum)[1], select_template(devices)[1]
    return [oldest] if oldest == newest else [oldest, newest]


def hands_over(p9):
    """Only the hosted job's P0+P9 step has a P12 step after it to take the Simulator."""
    return p9 and os.environ.get('GITHUB_ACTIONS') == 'true'


def oldest_template(devices):
    """The template of --oldest, or None when the newest run already covers it. Says what is not covered."""
    minimum = minimum_version()
    device_type, runtime, exact = select_oldest(devices, minimum)
    if not exact:
        print(f'::warning::CI SMOKE no iOS {minimum} runtime is installed; the oldest supported one is {runtime}',
              flush=True)
    if smoke_runtimes(devices, minimum) == [runtime]:
        print(f'CI SMOKE only one supported runtime is installed: {runtime}; the newest run covers it', flush=True)
        return None
    return device_type, runtime


def processes():
    """Every process as (pid, parent, %cpu, MiB resident, age, name)."""
    listing = subprocess.run(['ps', '-axo', 'pid=,ppid=,pcpu=,rss=,etime=,comm='], capture_output=True, text=True,
                             timeout=20, check=False).stdout
    rows = [line.split(None, 5) for line in listing.splitlines()]
    return [(int(pid), int(parent), float(cpu), int(resident) // 1024, age, Path(name).name)
            for pid, parent, cpu, resident, age, name in (row for row in rows if len(row) == 6)]


def report_load(label):
    """The busiest and the largest processes, in the job log."""
    try:
        rows = processes()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f'CI SMOKE {label}: no process list: {type(error).__name__}: {error}', flush=True)
        return
    busiest = sorted(rows, key=lambda row: -row[2])[:6]
    largest = sorted(rows, key=lambda row: -row[3])[:6]
    print(f'CI SMOKE {label} processes={len(rows)}', *(f'{name}[{pid}]={cpu:.0f}%' for pid, _, cpu, _, _, name in busiest),
          '|', *(f'{name}[{pid}]={size}MiB' for pid, _, _, size, _, name in largest), flush=True)


def family(rows, root):
    """`root` and every process below it, children before their parents."""
    found = [root]
    for pid in found:
        found += [row[0] for row in rows if row[1] == pid and row[0] not in found]
    return found[::-1]


def run_limited(command, env, limit=OLDEST_SECONDS, every=REPORT_SECONDS):
    """`subprocess.run(check=True)` that says what loads the machine and ends by itself. What the
    command started ends with it: an xcodebuild that is left keeps the Simulator busy."""
    started = time.monotonic()
    child = subprocess.Popen(command, env=env)
    while True:
        left = limit - (time.monotonic() - started)
        try:
            code = child.wait(timeout=max(0.0, min(every, left)))
        except subprocess.TimeoutExpired:
            report_load(f'{time.monotonic() - started:.0f} s')
            if time.monotonic() - started < limit:
                continue
            for pid in family(processes(), child.pid):
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            child.wait()
            raise subprocess.TimeoutExpired(command, limit) from None
        if code:
            raise subprocess.CalledProcessError(code, command)
        return


def main(p9=False, oldest=False):
    listing = subprocess.check_output(['xcrun', 'simctl', 'list', '--json', 'devices', 'available'], text=True)
    devices = json.loads(listing)['devices']
    template = oldest_template(devices) if oldest else select_template(devices)
    if template is None:
        return
    device_type, runtime = template
    device = subprocess.check_output(
        ['xcrun', 'simctl', 'create', 'yebisu CI smoke', device_type, runtime], text=True,
    ).strip()
    print(f'CI SMOKE simulator={device} type={device_type} runtime={runtime}', flush=True)
    passed = False
    started = time.time()
    try:
        # smoke-check.py builds, boots, installs, launches and calls smoke_oracle.
        # It uses ad-hoc simulator signing and the local P0 screen, with no peer.
        command = [sys.executable, str(Path(__file__).with_name('smoke-check.py'))]
        environment = {**os.environ, 'HERDR_IOS_SIMULATOR': device}
        if oldest:
            run_limited(command, environment)
        else:
            subprocess.run(command, env=environment, check=True)
        if p9:
            subprocess.run(
                [sys.executable, str(Path(__file__).with_name('p9-check.py'))],
                env={**os.environ, 'HERDR_IOS_SIMULATOR': device}, check=True,
            )
        passed = True
    finally:
        # Before the Simulator goes: a crash, or a launch that left no process, is explained only here.
        kept = EVIDENCE / ('crash-reports-oldest' if oldest else 'crash-reports')
        crash_reports.keep('CI SMOKE', device, started, kept, failed=not passed)
        if passed and hands_over(p9):
            HANDOVER.parent.mkdir(parents=True, exist_ok=True)
            HANDOVER.write_text(device + '\n')
            print(f'CI SMOKE handover simulator={device} to p12-ci.py ({HANDOVER.relative_to(ROOT)})', flush=True)
        else:
            # Delete only our disposable device, including after a failed smoke check.
            # shutdown may fail if the build failed before booting; delete must succeed.
            try:
                exit_code = subprocess.run(['xcrun', 'simctl', 'shutdown', device], check=False, timeout=90).returncode
            except subprocess.TimeoutExpired:
                exit_code = 'none in 90 s'
            subprocess.run(['xcrun', 'simctl', 'delete', device], check=True, timeout=90)
            print(f'CI SMOKE cleanup simulator={device} shutdown_exit={exit_code} deleted', flush=True)


if __name__ == '__main__':
    main(p9="--p9" in sys.argv, oldest="--oldest" in sys.argv)
