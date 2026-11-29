#!/usr/bin/env python3
"""SH1-347: run SmokeQA+AgentMenu.swift and judge what the receiving side got.

Builds the Simulator app with test-support (S1 reads qa.state.rename), installs it on HERDR_IOS_SIMULATOR, runs testAgentMenuHerdr1 (S1) and
testAgentMenuHerdr2 (S2; each judges its steps from qa.state), stops the app and only then reads
its receipts: the Herdr 1 wire peer's Documents/p4-peer.jsonl and the mock core's
Documents/agent-menu-core.jsonl (YEBISU_AGENT_MENU_QA). Pass: the tests' printed receipts are
whole and show one Open per test; the peer got exactly one pane.focus, for S1's agent pane; the
core got exactly one terminal.attach of t2 (a known terminal), at least one of t1 (the launch's,
proving the record works), no attach of an unknown terminal and no terminal.run or
terminal.kill; every line of both records parses; both tests ran (their final screenshots are in
the result) and xcodebuild exited 0. Writes summary.json into --out and exits 1 on any failure.
Simulator results do not prove a real trackpad's two-finger tap (AGENTS.md).

  agent-menu-check.py --out DIR --label NAME
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

TESTS = ('testAgentMenuHerdr1', 'testAgentMenuHerdr2')
SHOTS = ('agent-menu-h1', 'agent-menu-h2')
RECEIPT = 'AGENT MENU receipt '
STEPS = ('h1-start', 'h1-end', 'h2-start', 'h2-end')


def run(*command, **kwargs):
    print('AGENT MENU COMMAND', list(command), flush=True)
    return subprocess.run(command, check=True, text=True, **kwargs)


def parse_jsonl(text):
    """(records, broken lines): a line that does not parse as a JSON object is kept as broken."""
    records, broken = [], []
    for line in text.splitlines():
        if not line.strip():
            continue
        try:
            value = json.loads(line)
        except ValueError:
            broken.append(line)
            continue
        if isinstance(value, dict):
            records.append(value)
        else:
            broken.append(line)
    return records, broken


def receipts(stdout):
    """The tests' printed receipts by step, and the receipt lines that did not parse."""
    found, broken = {}, []
    for line in stdout.splitlines():
        at = line.find(RECEIPT)
        if at < 0:
            continue
        records, bad = parse_jsonl(line[at + len(RECEIPT):])
        broken.extend(bad)
        for record in records:
            found.setdefault(record.get('step'), []).append(record)
    return found, broken


def peer_focuses(records):
    """The pane ids of the pane.focus endpoint requests in the peer's log."""
    focused = []
    for record in records:
        if len(record) != 1:
            continue
        (tag, body), = record.items()
        if tag != 'ClientShellEndpointRequest' or not isinstance(body, dict):
            continue
        try:
            request = json.loads(body.get('request') or '')
        except ValueError:
            continue
        if isinstance(request, dict) and request.get('method') == 'pane.focus':
            focused.append((request.get('params') or {}).get('pane_id'))
    return focused


def verdicts(peer, peer_broken, core, core_broken, found, receipt_broken, xcode_exit, shots):
    """Each check's (pass, detail)."""
    checked = {'xcodebuild': (xcode_exit == 0, 'exit %s' % xcode_exit),
               'receipts-whole': (not receipt_broken and all(len(found.get(step, [])) == 1 for step in STEPS),
                                  json.dumps({'steps': {s: len(found.get(s, [])) for s in STEPS},
                                              'broken': receipt_broken}))}
    one = lambda step: (found.get(step) or [{}])[0]
    pane = one('h1-start').get('pane')
    focuses = peer_focuses(peer)
    checked['herdr1-open-once'] = (one('h1-end').get('open') == 1 and one('h1-start').get('open') == 0,
                                   json.dumps([one('h1-start'), one('h1-end')]))
    checked['herdr1-focus'] = (pane is not None and focuses == [pane], json.dumps({'pane': pane, 'focuses': focuses}))
    # A broken peer line may be a second pane.focus: "exactly one" is unproven.
    checked['peer-record-whole'] = (not peer_broken, json.dumps(peer_broken))
    attaches = [r for r in core if r.get('method') == 'terminal.attach']
    t2 = [r for r in attaches if r.get('terminal') == 't2']
    t1 = [r for r in attaches if r.get('terminal') == 't1']
    unknown = [r for r in attaches if r.get('known') is not True]
    spawned = [r for r in core if r.get('method') in ('terminal.run', 'terminal.kill')]
    checked['herdr2-open-once'] = (one('h2-end').get('open') == 1 and one('h2-start').get('open') == 0
                                   and one('h2-end').get('pane') == 't2',
                                   json.dumps([one('h2-start'), one('h2-end')]))
    checked['herdr2-attach-t2'] = (len(t2) == 1 and t2[0].get('known') is True, json.dumps(t2))
    checked['herdr2-record-live'] = (len(t1) >= 1, '%d t1 attach(es)' % len(t1))
    checked['herdr2-no-stray'] = (not unknown and not spawned, json.dumps(unknown + spawned))
    checked['core-record-whole'] = (not core_broken, json.dumps(core_broken))
    for shot in SHOTS:
        checked['ran-' + shot] = (shot in shots, 'attachment %s' % ('found' if shot in shots else 'missing'))
    return checked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--label', required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    os.chdir(root)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    # test-support: S1 reads qa.state.rename, which only that build publishes (shell/rename/qa.rs).
    app = run('bash', 'scripts/ios/bundle.sh', '--package', 'yebisu', '--bin', 'yebisu', '--features', 'test-support',
              capture_output=True)
    print(app.stderr[-4000:], flush=True)
    app_path = app.stdout.strip().splitlines()[-1]
    resolved = subprocess.check_output(['bash', '-c', 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"'], text=True)
    device = resolved.split()[0]
    subprocess.run(['xcrun', 'simctl', 'terminate', device, 'com.shin1ohno.yebisu'], text=True, capture_output=True)
    run('xcrun', 'simctl', 'install', device, app_path)
    container = Path(subprocess.check_output(['xcrun', 'simctl', 'get_app_container', device, 'com.shin1ohno.yebisu', 'data'], text=True).strip())
    peer_path = container / 'Documents/p4-peer.jsonl'
    core_path = container / 'Documents/agent-menu-core.jsonl'
    for path in (peer_path, core_path):
        if path.exists():
            path.unlink()
    spec = root / 'scripts/ios/smoke-qa'
    run('xcodegen', 'generate', '--spec', str(spec / 'project.yml'), '--project', str(spec))
    result = out / 'result.xcresult'
    if result.exists():
        shutil.rmtree(result)
    command = ['xcodebuild', 'test', '-project', str(spec / 'SmokeOracle.xcodeproj'), '-scheme', 'SmokeOracle',
               '-test-timeouts-enabled', 'YES',
               '-destination', 'id=' + device, '-derivedDataPath', str(root / 'target/ios-smoke/build'),
               '-resultBundlePath', str(result), 'CODE_SIGNING_ALLOWED=NO']
    command += ['-only-testing:SmokeOracle/SmokeQA/%s()' % name for name in TESTS]
    test = subprocess.run(command, text=True, capture_output=True)
    (out / 'xctest.stdout').write_text(test.stdout)
    (out / 'xctest.stderr').write_text(test.stderr)
    print('AGENT MENU xcodebuild exit', test.returncode, flush=True)
    for line in test.stdout.splitlines():
        if line.startswith(('AGENT MENU', 'QAAX press', 'QA-RESEND')) or 'error:' in line or 'Test Case' in line:
            print(line, flush=True)
    # The app is stopped before its receipts are read.
    subprocess.run(['xcrun', 'simctl', 'terminate', device, 'com.shin1ohno.yebisu'], text=True, capture_output=True)
    peer, peer_broken = parse_jsonl(peer_path.read_text() if peer_path.is_file() else '')
    core, core_broken = parse_jsonl(core_path.read_text() if core_path.is_file() else '')
    for path in (peer_path, core_path):
        if path.is_file():
            shutil.copyfile(path, out / path.name)
    export = out / 'attachments'
    if export.exists():
        shutil.rmtree(export)
    subprocess.run(['xcrun', 'xcresulttool', 'export', 'attachments', '--path', str(result), '--output-path', str(export)],
                   text=True, capture_output=True)
    shots = set()
    manifest = export / 'manifest.json'
    if manifest.is_file():
        for case in json.loads(manifest.read_text()):
            for attachment in case['attachments']:
                name = attachment['suggestedHumanReadableName'].split('_0_')[0]
                shots.add(name)
                shutil.copyfile(export / attachment['exportedFileName'], out / (name + '.png'))
    found, receipt_broken = receipts(test.stdout)
    checked = verdicts(peer, peer_broken, core, core_broken, found, receipt_broken, test.returncode, shots)
    summary = {'label': args.label, 'xcodebuild_exit': test.returncode, 'peer_records': len(peer),
               'core_records': len(core),
               'verdicts': {name: {'pass': ok, 'detail': detail} for name, (ok, detail) in checked.items()}}
    (out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    for name, (ok, detail) in checked.items():
        print('AGENT MENU', args.label, name, 'PASS' if ok else 'FAIL', detail, flush=True)
    return 0 if all(ok for ok, _ in checked.values()) else 1


if __name__ == '__main__':
    sys.exit(main())
