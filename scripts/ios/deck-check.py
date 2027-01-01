#!/usr/bin/env python3
"""The answer deck on disposable iPad Simulators: pictures of every state, and whole nights of answers.

Builds the XCTest bundle first (a mistake there shows in minutes), then the Simulator app, and for each
device of DEVICES makes a Simulator of its own, runs that device's DeckQA tests on it, stops the app and
only then reads what it wrote. One of them is played once more with this Mac's own keys. deck_oracle.py judges the lines: every answer went to the question and
version that was drawn when it was pressed, arrived once and as the test meant it; and a card replaced
under a resting finger got none. Writes into --out: shots/<device>-<orientation>-<state>.png, for each
device the xcodebuild log, the result bundle and the app's lines, and summary.json. Deletes only the
Simulators it made. A Simulator proves no physical finger, hardware keyboard or Japanese input
(AGENTS.md).

  deck-check.py [--out target/ios-deck] [--devices ipad13,ipad-small]
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import crash_reports  # noqa: E402
import deck_keys  # noqa: E402
import deck_oracle  # noqa: E402
import resend_budget  # noqa: E402
import sim_ready  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
BUNDLE_ID = 'com.shin1ohno.yebisu'
NIGHT = ROOT / 'crates/yebisu/fixtures/answer-deck/night.json'
SPEC = ROOT / 'scripts/ios/smoke-qa'
# Each device's label, the device names that will do (the first that is installed) and its tests with the
# name of the app's lines. The built-in night is answered once with a finger and once with keys.
DEVICES = {
    'ipad13': (('iPad Pro 13-inch',), {
        'testDeckShotsLandscape': 'shots-landscape', 'testDeckShotsPortrait': 'shots-portrait',
        'testDeckShotsWindow': 'shots-window', 'testDeckWindowTyping': 'window-typing',
        'testDeckNightTouch': 'night-touch', 'testDeckFingerDown': 'finger-down'}),
    'ipad-small': (('iPad mini', 'iPad Pro 11-inch', 'iPad Air 11-inch'), {
        'testDeckShotsLandscape': 'shots-landscape', 'testDeckShotsPortrait': 'shots-portrait',
        'testDeckShotsCompact': 'shots-compact', 'testDeckNightKeys': 'night-keys'}),
}
# The device whose night is played once more with the keys of this Mac (deck_keys.py).
KEYS = 'ipad-small'
SHOWN = ('DECK ', 'QA-RESEND', 'QAAX touch-ready', 'Test Case', 'Test case', '** ')


def run(*command, **kwargs):
    print('DECK COMMAND', ' '.join(map(str, command)), flush=True)
    return subprocess.run([str(word) for word in command], text=True, **{'check': True, **kwargs})


def select(devices, names):
    """(device type, runtime, name) of the newest installed iOS that has a device named like the first
    possible of `names`."""
    for wanted in names:
        found = []
        for runtime, entries in devices.items():
            version = re.search(r'\.iOS-(\d+(?:-\d+)*)$', runtime)
            if version is None:
                continue
            number = tuple(int(part) for part in version.group(1).split('-'))
            found += [(number, runtime, entry['deviceTypeIdentifier'], entry['name']) for entry in entries
                      if entry['isAvailable'] and entry['name'].startswith(wanted)]
        if found:
            _, runtime, device_type, name = max(found)
            return device_type, runtime, name
    raise RuntimeError(f'no available Simulator of {names}; see xcrun simctl list devices available')


def build(derived):
    """Builds the XCTest bundle, then the app; returns the app's path."""
    run('xcodegen', 'generate', '--spec', SPEC / 'project.yml', '--project', SPEC)
    tests = run('xcodebuild', 'build-for-testing', '-project', SPEC / 'SmokeOracle.xcodeproj', '-scheme', 'SmokeOracle',
                '-destination', 'generic/platform=iOS Simulator', '-derivedDataPath', derived, 'CODE_SIGNING_ALLOWED=NO',
                check=False, capture_output=True)
    if tests.returncode != 0:
        lines = (tests.stdout + tests.stderr).splitlines()
        print('\n'.join([line for line in lines if 'error:' in line][:40] or lines[-60:]), flush=True)
        raise SystemExit('the XCTest bundle did not build')
    bundle = run('bash', 'scripts/ios/bundle.sh', '--package', 'yebisu', '--bin', 'yebisu', cwd=ROOT, stdout=subprocess.PIPE)
    return bundle.stdout.strip().splitlines()[-1]


def attachments(result, out):
    """Copies the pictures of a result bundle to `out`, a pair of a folder and a prefix; their names."""
    folder, prefix = out
    export = folder.parent / f'attachments-{prefix}'
    shutil.rmtree(export, ignore_errors=True)
    run('xcrun', 'xcresulttool', 'export', 'attachments', '--path', result, '--output-path', export, check=False)
    names = set()
    manifest = export / 'manifest.json'
    for case in json.loads(manifest.read_text()) if manifest.is_file() else []:
        for attachment in case['attachments']:
            name = attachment['suggestedHumanReadableName'].split('_0_')[0]
            if attachment['exportedFileName'].endswith('.png'):
                names.add(name)
                shutil.copyfile(export / attachment['exportedFileName'], folder / f'{prefix}-{name}.png')
    shutil.rmtree(export, ignore_errors=True)
    return names


def judge(label, output, directory, names):
    """{test: its problems} of one device's run."""
    passed, meant = deck_oracle.passed_tests(output), deck_oracle.presses(output)
    verdicts = {}
    for test, log in DEVICES[label][1].items():
        problems = [] if test in passed else ['the test did not pass']
        try:
            lines, pressed = deck_oracle.last_launch(directory, log)
            problems += pressed
            problems += deck_oracle.judge_answers(lines, meant.get(test, []))
            if test == 'testDeckFingerDown':
                problems += deck_oracle.judge_finger(lines)
        except (OSError, ValueError, KeyError) as error:
            problems.append(f'the lines of the app: {error!r}')
        problems += [f'no picture of {name}' for name in deck_oracle.missing_pictures(names, log)]
        verdicts[test] = problems
    return verdicts


def play_keys(device, documents, directory):
    """The problems of the night that is answered with this Mac's keys."""
    try:
        taken = deck_keys.night(device, BUNDLE_ID, documents, directory / 'keys-mac.png')
        print(f'DECK KEYS answered {len(taken)} cards', flush=True)
        problems = []
    except (deck_keys.NoKeys, RuntimeError, OSError, ValueError, subprocess.SubprocessError) as error:
        problems = [f'{type(error).__name__}: {error}']
    subprocess.run(['xcrun', 'simctl', 'io', device, 'screenshot', str(directory / 'keys.png')], text=True, capture_output=True)
    subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE_ID], text=True, capture_output=True)
    try:
        lines = deck_oracle.read_lines((documents / deck_keys.LOG).read_text())
    except (OSError, ValueError) as error:
        return [*problems, f'the lines of the app: {error!r}']
    if not any(line['kind'] == 'key' and line['key'] == 'enter' for line in lines):
        problems.append('no Return reached the deck')
    return problems + deck_oracle.judge_answers(lines, None)


def check(label, app, derived, out):
    """Runs one device's tests on a Simulator of its own and judges them."""
    listing = subprocess.check_output(['xcrun', 'simctl', 'list', '--json', 'devices', 'available'], text=True)
    device_type, runtime, name = select(json.loads(listing)['devices'], DEVICES[label][0])
    directory = out / label
    shutil.rmtree(directory, ignore_errors=True)
    directory.mkdir(parents=True)
    device = subprocess.check_output(['xcrun', 'simctl', 'create', f'yebisu deck {label}', device_type, runtime], text=True).strip()
    print(f'DECK simulator={device} {name} {runtime}', flush=True)
    started = time.time()
    output, names, keys = '', set(), None
    try:
        run('bash', '-c', 'source scripts/ios/lib.sh; ios_sim_boot "$1"', 'boot', device, cwd=ROOT)
        run('xcrun', 'simctl', 'install', device, app)
        print(f'DECK {label} installed after {time.time() - started:.0f} s', flush=True)
        result = directory / 'result.xcresult'
        command = ['xcodebuild', 'test-without-building', '-project', str(SPEC / 'SmokeOracle.xcodeproj'), '-scheme', 'SmokeOracle',
                   '-destination', 'id=' + device, '-derivedDataPath', str(derived), '-resultBundlePath', str(result),
                   '-test-timeouts-enabled', 'YES', 'CODE_SIGNING_ALLOWED=NO']
        command += [f'-only-testing:SmokeOracle/DeckQA/{test}' for test in DEVICES[label][1]]
        environment = {**os.environ, 'TEST_RUNNER_DECK_NIGHTS': str(out / 'nights')}
        tested = sim_ready.run_test(command, lambda: subprocess.run(command, text=True, capture_output=True, env=environment))
        output = tested.stdout
        (directory / 'xcodebuild.log').write_text(tested.stdout + '\n' + tested.stderr)
        for line in output.splitlines():
            if line.startswith(SHOWN) or 'error:' in line:
                print(line[:1500], flush=True)
        # The app is stopped before its lines are read.
        subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE_ID], text=True, capture_output=True)
        container = subprocess.check_output(['xcrun', 'simctl', 'get_app_container', device, BUNDLE_ID, 'data'], text=True).strip()
        documents = Path(container) / 'Documents'
        if label == KEYS:
            keys = play_keys(device, documents, directory)
        for path in [*documents.glob('deck-*.jsonl'), documents / 'app-stderr.log']:
            if path.is_file():
                shutil.copyfile(path, directory / path.name)
        names = attachments(result, (out / 'shots', label))
    finally:
        crash_reports.copy_since(started, directory / 'crash-reports')
        resend_budget.record(f'deck-{label}', output)
        shutdown = subprocess.run(['xcrun', 'simctl', 'shutdown', device], check=False)
        subprocess.run(['xcrun', 'simctl', 'delete', device], check=True)
        print(f'DECK cleanup simulator={device} shutdown_exit={shutdown.returncode} deleted', flush=True)
    tests = judge(label, output, directory, names)
    if keys is not None:
        tests['the keys of this Mac'] = keys
    return {'device': name, 'runtime': runtime, 'seconds': round(time.time() - started), 'pictures': sorted(names), 'tests': tests}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', type=Path, default=ROOT / 'target/ios-deck')
    parser.add_argument('--devices', default=','.join(DEVICES), help='comma list of ' + ', '.join(DEVICES))
    args = parser.parse_args()
    out = args.out.resolve()
    shutil.rmtree(out / 'shots', ignore_errors=True)
    (out / 'shots').mkdir(parents=True)
    (out / 'nights').mkdir(exist_ok=True)
    for name, night in deck_oracle.nights(json.loads(NIGHT.read_text()), time.time_ns() // 1_000_000).items():
        (out / 'nights' / f'{name}.json').write_text(json.dumps(night, ensure_ascii=False))
    derived = ROOT / 'target/ios-deck-build'
    app = build(derived)
    summary, failed = {}, []
    for label in args.devices.split(','):
        try:
            summary[label] = check(label, app, derived, out)
        except (OSError, subprocess.SubprocessError, RuntimeError) as error:
            summary[label] = {'tests': {'the run': [repr(error)]}}
        for test, problems in summary[label]['tests'].items():
            print('DECK', label, test, 'FAIL' if problems else 'PASS', flush=True)
            for problem in problems:
                print('  ', problem[:1500], flush=True)
            failed += [f'{label} {test}'] if problems else []
        (out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    print('DECK CHECK', 'FAILED: ' + ', '.join(failed) if failed else 'PASSED', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
