#!/usr/bin/env python3
"""Issue #143: drive rename in place on the Simulator and judge each step.

Builds the Simulator app with `test-support` (herdr-uikit's `native_inline_field_state`, the
`rename-state` records of shell/rename/qa.rs), installs it on HERDR_IOS_SIMULATOR, runs
SmokeQA/testRenameInPlace, stops the app and copies Documents/p0-smoke.jsonl (the app's records)
and Documents/p4-peer.jsonl (what the wire peer received). The test prints `RENAME_STEP <name>
<unix time>` before each step and types a marker letter into the terminal after each close, so the
records split by time and the peer log by marker (the same shape as prefix-check.py and
search-check.py).

Prints one `RENAME <step> PASS|FAIL <reason>` line per step, writes summary.json into --out and
exits non-zero on any failed step. Simulator results do not prove real IME, hardware keyboard,
Escape or Pencil behavior (AGENTS.md; docs/rename.md).

`--suite` picks the test: `inplace` (R1-R5, the default), `more` (S7 the field follows its agent
row when the peer adds an agent above it and when the window turns, S8 the rail's Rename),
`herdr2` (S10 Herdr 2's disabled Renames) or `menus` (S9 the OS menu bar's Rename Tab and Rename
Space, run by P12QA in scripts/ios/p12-qa).
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

BUNDLE = 'com.shin1ohno.yebisu'
STEPS = ('R1', 'R2', 'R2b', 'R3', 'R4', 'R5')
MARKERS = {'R1': 'z', 'R2': 'y', 'R2b': 'u', 'R3': 'x', 'R4': 'w', 'R5': 'v'}
PASTED = 'renamepasteword'
# R4's Paste from the field's edit menu (S6, #213): a word of its own, seen in the field's text.
MENU_PASTED = 'renamemenupaste'
HERDR2 = 'Not available on Herdr 2 yet'
# #144 D3: Herdr 2 renames the spaces and tabs of the `default` session's herdr-app document; the
# mock serves none, so Rename Space and the tab's Rename... say why (Rename Pane keeps HERDR2).
NOT_IN_DOCUMENT = 'Only herdr-app spaces and tabs can be renamed'
# `--suite more`: the marker typed after each step's close.
MORE_ORDER = (('S7', 't'), ('S8', 's'))
SMOKE = ('scripts/ios/smoke-qa', 'SmokeOracle.xcodeproj', 'SmokeOracle', 'target/ios-smoke/build')
SUITES = {
    'inplace': SMOKE + ('SmokeOracle/SmokeQA/testRenameInPlace',),
    'more': SMOKE + ('SmokeOracle/SmokeQA/testRenameMore',),
    'herdr2': SMOKE + ('SmokeOracle/SmokeQA/testRenameHerdr2',),
    'menus': ('scripts/ios/p12-qa', 'P12Oracle.xcodeproj', 'P12Oracle', 'target/ios-p12-rename/build',
              'P12Oracle/P12QA/testRenameMenus'),
}


def run(*command, **kwargs):
    print('RENAME COMMAND', list(command), flush=True)
    return subprocess.run(command, check=True, text=True, **kwargs)


def peer_events(record):
    """('rpc', method, params) for an endpoint request, ('text'|'paste'|'key', detail) for pane
    input, in one peer record (serde's externally tagged ClientMessage)."""
    if not isinstance(record, dict) or len(record) != 1:
        return []
    (tag, body), = record.items()
    if not isinstance(body, dict):
        return []
    if tag == 'ClientShellEndpointRequest':
        try:
            request = json.loads(body.get('request') or '{}')
        except ValueError:
            return []
        if not isinstance(request, dict):
            return []
        return [('rpc', request.get('method'), request.get('params'))]
    found = []
    if tag == 'ClientShellPaneInput':
        for event in body.get('events') or []:
            if not isinstance(event, dict):
                continue
            if 'TextCommit' in event:
                found.append(('text', event['TextCommit']))
            elif 'Paste' in event:
                found.append(('paste', event['Paste']))
            elif isinstance(event.get('Key'), dict) and event['Key'].get('kind') == 'Press':
                found.append(('key', event['Key'].get('code')))
    return found


def split_peer(records, order=None):
    """The peer's events before each step's marker, in step order; `rest` after the last."""
    flat = [item for record in records for item in peer_events(record)]
    steps, current, index = {}, [], 0
    order = list(order) if order is not None else [(step, MARKERS[step]) for step in STEPS]
    for item in flat:
        if index < len(order) and item[:2] == ('text', order[index][1]):
            steps[order[index][0]] = current
            current, index = [], index + 1
        else:
            current.append(item)
    steps['rest'] = current
    return flat, steps


def step_times(stdout):
    found = []
    for line in stdout.splitlines():
        parts = line.split()
        if len(parts) >= 3 and parts[0] == 'RENAME_STEP':
            try:
                found.append((parts[1], float(parts[2])))
            except ValueError:
                continue
    return found


def by_step(records, times):
    states = [r for r in records if isinstance(r, dict) and r.get('kind') == 'rename-state'
              and isinstance(r.get('time'), (int, float))]
    windows = {}
    for index, (name, start) in enumerate(times):
        end = times[index + 1][1] if index + 1 < len(times) else float('inf')
        windows[name] = [r for r in states if start <= r['time'] < end]
    return windows


def renames(events, method=None):
    return [e for e in events if e[0] == 'rpc' and str(e[1]).endswith('.rename')
            and (method is None or e[1] == method)]


def inputs(events):
    return [e for e in events if e[0] != 'rpc']


def up(record):
    """The field owns first responder and neither GPUI view does."""
    sdk = record.get('sdk') or {}
    return (record.get('open') is True and sdk.get('field_first_responder') is True
            and sdk.get('gpui_text_first_responder') is False
            and sdk.get('gpui_drawing_first_responder') is False)


def cancelled_touches(records, times, name):
    """Touches UIKit cancelled during step `name` (a system gesture took them)."""
    bounds = dict(times)
    order = [step for step, _ in times]
    if name not in bounds:
        return 0
    at = order.index(name)
    end = times[at + 1][1] if at + 1 < len(times) else float('inf')
    return sum(1 for r in records if isinstance(r, dict) and r.get('kind') == 'input-receipt'
               and r.get('stage') == 'cancelled' and bounds[name] <= r.get('time', 0) < end)


def verdicts(windows, steps, cancelled=None):
    """(ok, reason) per step; ok is None (UNVERIFIED) for a double tap whose second touch UIKit
    cancelled: the Simulator then cannot show the gesture (device check D4)."""
    cancelled = cancelled or {}
    result = {}

    def check(name, ok, reason):
        result[name] = (bool(ok), reason)


    def opened(name):
        return any(up(r) for r in windows.get(name, []))

    r1 = steps.get('R1', [])
    check('R1', opened('R1') and [e[2] for e in renames(r1)] == [{'workspace_id': 'w1', 'label': 'ship'}]
          and not inputs(r1),
          f'opened={opened("R1")} renames={renames(r1)} inputs={inputs(r1)}')
    r2 = steps.get('R2', [])
    tab = renames(r2, 'tab.rename')
    check('R2', opened('R2') and len(tab) == 1 and (tab[0][2] or {}).get('label') == 'build'
          and len(renames(r2)) == 1 and not inputs(r2),
          f'opened={opened("R2")} renames={renames(r2)} inputs={inputs(r2)}')
    if not result['R2'][0] and not opened('R2') and cancelled.get('R2'):
        result['R2'] = (None, f'UIKit cancelled {cancelled["R2"]} touch(es) of the double tap at the top '
                              'of the window; not shown in this Simulator (device check D4)')
    r2b = steps.get('R2b', [])
    space = renames(r2b, 'workspace.rename')
    moves = [e for e in r2b if e[0] == 'rpc' and e[1] == 'workspace.focus']
    check('R2b', opened('R2b') and len(space) == 1 and (space[0][2] or {}).get('label') == 'space2'
          and len(moves) <= 1 and not inputs(r2b),
          f'opened={opened("R2b")} renames={renames(r2b)} moves={len(moves)} inputs={inputs(r2b)}')
    r3 = steps.get('R3', [])
    check('R3', opened('R3') and not renames(r3) and not inputs(r3),
          f'opened={opened("R3")} renames={renames(r3)} inputs={inputs(r3)}')
    r4 = steps.get('R4', [])
    leaked = [e for e in inputs(r4) if PASTED in str(e[1]) or MENU_PASTED in str(e[1]) or e[1] in ('q', 'b')]
    menu_pasted = any(MENU_PASTED in str((r.get('sdk') or {}).get('text') or '') for r in windows.get('R4', []))
    check('R4', opened('R4') and menu_pasted and not renames(r4) and not inputs(r4),
          f'opened={opened("R4")} menu_paste_in_field={menu_pasted} renames={renames(r4)} '
          f'inputs={inputs(r4)} leaked={leaked}')
    r5 = steps.get('R5', [])
    languages = sorted({(r.get('sdk') or {}).get('primary_language') for r in windows.get('R5', [])} - {None})
    marked = any((r.get('sdk') or {}).get('marked') for r in windows.get('R5', []))
    # Without a composition the first Return commits and closes, so the second reaches the
    # terminal after the restore: that one Return is expected, nothing else.
    extra = inputs(r5)
    expected_extra = [] if marked else [('key', 'Enter')]
    check('R5', opened('R5') and len(renames(r5, 'workspace.rename')) == 1 and extra in ([], expected_extra),
          f'opened={opened("R5")} renames={renames(r5)} languages={languages} marked_seen={marked} '
          f'(composition is recorded, not required: Simulator)')
    return result


def expected_frame(slot):
    """The field's rectangle over the anchor's slot (herdr-uikit's default style: 4 pt and 2 pt
    past the label, at least 120 pt wide)."""
    x, y, w, h = slot
    return [x - 4, y - 2, max(w + 8, 120), h + 4]


def aligned(record):
    """The SDK's field frame is within 1 pt of the rectangle over yebisu's slot."""
    slot, frame = record.get('slot'), (record.get('sdk') or {}).get('frame')
    if not (isinstance(slot, list) and isinstance(frame, list) and len(slot) == len(frame) == 4):
        return False
    return all(abs(a - b) <= 1 for a, b in zip(frame, expected_frame(slot)))


def more_verdicts(windows, steps, inserted):
    """S7, S8 (`--suite more`). `inserted` holds the times the peer added the agent above."""
    result = {}
    s7_names = ('S7', 'S7-portrait', 'S7-landscape')
    s7 = [r for name in s7_names for r in windows.get(name, [])]
    shown = [r for r in s7 if up(r) and r.get('anchor') == 'AgentRow' and r.get('slot')]
    at = inserted[0] if inserted else None
    before = [r['slot'] for r in shown if at is not None and r['time'] < at]
    after = [r['slot'] for r in shown if at is not None and r['time'] >= at]
    moved = bool(before and after and after[-1] != before[0])
    last = {name: next((r for r in reversed(windows.get(name, []))
                        if up(r) and r.get('anchor') == 'AgentRow' and r.get('slot')), None)
            for name in s7_names}
    lined = {name: bool(r and aligned(r)) for name, r in last.items()}
    s7_peer = steps.get('S7', [])
    result['S7'] = (bool(shown) and moved and all(lined.values()) and not renames(s7_peer)
                    and not inputs(s7_peer),
                    f'opened={bool(shown)} inserted={inserted[:1]} slot {before[:1]} -> {after[-1:]} '
                    f'aligned={lined} last={ {n: (r or {}).get("slot") for n, r in last.items()} } '
                    f'frames={ {n: ((r or {}).get("sdk") or {}).get("frame") for n, r in last.items()} } '
                    f'renames={renames(s7_peer)} inputs={inputs(s7_peer)}')
    s8 = windows.get('S8', [])
    s8_peer = steps.get('S8', [])
    header = any(up(r) and r.get('anchor') == 'RailHeader' for r in s8)
    rail = any(r.get('rail') is True for r in s8)
    sent = [e[2] for e in renames(s8_peer, 'workspace.rename')]
    result['S8'] = (header and rail and len(renames(s8_peer)) == 1 and len(sent) == 1
                    and (sent[0] or {}).get('label') == 'railname' and not inputs(s8_peer),
                    f'rail={rail} header_field={header} renames={renames(s8_peer)} inputs={inputs(s8_peer)}')
    return result


def herdr2_verdicts(windows):
    """S10 (`--suite herdr2`): the palette's and the tab menu's Rename disabled with the reason
    (#144 D3: no document space or tab to rename on the mock), and no field ever opened."""
    every = [r for records in windows.values() for r in records]
    rows = [row for r in windows.get('S10-palette', []) for row in (r.get('palette') or [])]
    disabled = {row.get('label') for row in rows
                if row.get('enabled') is False and row.get('reason') == NOT_IN_DOCUMENT}
    menus = [r.get('tab_menu') for r in windows.get('S10-tab', []) if r.get('tab_menu')]
    tab = any(m.get('core') is True and m.get('rename_reason') == NOT_IN_DOCUMENT for m in menus)
    opened = any(r.get('open') is True for r in every)
    return {
        'S10-palette': ('Rename Space' in disabled and not opened,
                        f'disabled_with_reason={sorted(disabled)} rows={rows[-3:]} opened={opened}'),
        'S10-tab': (tab and not opened, f'tab_menus={menus[-1:]} opened={opened}'),
    }


def menus_verdicts(windows):
    """S9 (`--suite menus`): each OS menu pick opened the field over its own anchor."""
    def over(name, anchor):
        return any(up(r) and r.get('anchor') == anchor for r in windows.get(name, []))
    return {
        'S9-tab': (over('S9-tab', 'TabLabel'), f'records={len(windows.get("S9-tab", []))}'),
        'S9-space': (over('S9-space', 'SpaceRow'), f'records={len(windows.get("S9-space", []))}'),
    }


def read_jsonl(path):
    records = []
    if path.is_file():
        for line in path.read_text().splitlines():
            try:
                records.append(json.loads(line))
            except ValueError:
                continue
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--label', required=True)
    parser.add_argument('--suite', choices=sorted(SUITES), default='inplace')
    args = parser.parse_args()
    spec_dir, project, scheme, derived, only = SUITES[args.suite]
    root = Path(__file__).resolve().parents[2]
    os.chdir(root)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    app = run('bash', 'scripts/ios/bundle.sh', '--package', 'yebisu', '--bin', 'yebisu', '--features', 'test-support',
              capture_output=True)
    print(app.stderr[-4000:], flush=True)
    app_path = app.stdout.strip().splitlines()[-1]
    resolved = subprocess.check_output(['bash', '-c', 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"'],
                                       text=True)
    device = resolved.split()[0]
    subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE], text=True, capture_output=True)
    run('xcrun', 'simctl', 'install', device, app_path)
    container = Path(subprocess.check_output(['xcrun', 'simctl', 'get_app_container', device, BUNDLE, 'data'],
                                             text=True).strip())
    documents = container / 'Documents'
    for leftover in ('p4-peer.jsonl', 'p0-smoke.jsonl'):
        if (documents / leftover).exists():
            (documents / leftover).unlink()
    spec = root / spec_dir
    if args.suite == 'menus':
        # As p12-check.py: P12QA builds from a copy with SmokeQA's QA layer helper and idle guard beside it.
        copy = out / 'p12-project'
        if copy.exists():
            shutil.rmtree(copy)
        shutil.copytree(spec, copy)
        for helper in ('QAAx.swift', 'QAIdleGuard.swift'):
            shutil.copyfile(root / 'scripts/ios/smoke-qa/Tests' / helper, copy / 'Tests' / helper)
        spec = copy
    run('xcodegen', 'generate', '--spec', str(spec / 'project.yml'), '--project', str(spec))
    result = out / 'result.xcresult'
    if result.exists():
        shutil.rmtree(result)
    test = subprocess.run(['xcodebuild', 'test', '-project', str(spec / project), '-scheme', scheme,
                           '-destination', 'id=' + device, '-derivedDataPath', str(root / derived),
                           '-resultBundlePath', str(result), 'CODE_SIGNING_ALLOWED=NO',
                           '-only-testing:' + only],
                          text=True, capture_output=True)
    (out / 'xctest.stdout').write_text(test.stdout)
    (out / 'xctest.stderr').write_text(test.stderr)
    print('RENAME xcodebuild exit', test.returncode, flush=True)
    subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE], text=True, capture_output=True)
    for source, target in (('p4-peer.jsonl', 'peer.jsonl'), ('p0-smoke.jsonl', 'app.jsonl')):
        if (documents / source).is_file():
            shutil.copyfile(documents / source, out / target)
    records, peer = read_jsonl(out / 'app.jsonl'), read_jsonl(out / 'peer.jsonl')
    times = step_times(test.stdout)
    windows = by_step(records, times)
    if args.suite == 'more':
        flat, steps = split_peer(peer, MORE_ORDER)
        inserted = [r['time'] for r in peer if isinstance(r, dict) and r.get('kind') == 'rename-agent-inserted'
                    and isinstance(r.get('time'), (int, float))]
        outcome = more_verdicts(windows, steps, inserted)
    elif args.suite == 'herdr2':
        flat, steps = split_peer(peer, ())
        outcome = herdr2_verdicts(windows)
    elif args.suite == 'menus':
        flat, steps = split_peer(peer, ())
        outcome = menus_verdicts(windows)
    else:
        flat, steps = split_peer(peer)
        cancelled = {name: cancelled_touches(records, times, name) for name in STEPS}
        outcome = verdicts(windows, steps, cancelled)
    summary = {
        'suite': args.suite,
        'label': args.label,
        'xcodebuild_exit': test.returncode,
        'records': len(records),
        'peer_events': flat,
        'peer_steps': steps,
        'steps': {name: {'ok': ok, 'reason': reason, 'records': len(windows.get(name, []))}
                  for name, (ok, reason) in outcome.items()},
    }
    (out / 'summary.json').write_text(json.dumps(summary, indent=2, default=str) + '\n')
    failed = False
    for name, (ok, reason) in outcome.items():
        print('RENAME', name, {True: 'PASS', False: 'FAIL', None: 'UNVERIFIED'}[ok], reason, flush=True)
        failed |= ok is False
    sys.exit(1 if failed else 0)


if __name__ == '__main__':
    main()
