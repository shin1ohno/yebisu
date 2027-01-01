#!/usr/bin/env python3
"""Play a recording in yebisu's remote window on the Simulator and judge it (docs/remote-scene.md).

Makes the recording and what is known of its pictures from the fixture of yebisu-scene-wire
(its example `record-scene`), builds the Simulator app, installs it on HERDR_IOS_SIMULATOR and
runs SmokeQA/testRemoteScene: YEBISU_REMOTE_SCENE_QA names the recording, and the app plays it
from a stand-in host in its own process, so neither SSH nor a host is needed. Then it reads
the REMOTE_OBS lines the test printed, the test's screenshots, Documents/p0-smoke.jsonl
(`remote-input`: every message the surface sent) and Documents/p4-peer.jsonl (what the terminal
behind the window got).

Prints one `REMOTE <case> PASS|FAIL <reason>` line per case, writes summary.json into --out and
exits non-zero on any failed case. A Simulator result proves neither real IME nor a hardware
keyboard, nor a link with delay, nor the speed of an iPad (AGENTS.md).

  remote-scene-check.py [--out DIR] [--label L] [--app APP]
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

BUNDLE = 'com.shin1ohno.yebisu'
STEPS = ('first', 'tapped', 'held', 'control', 'keyboard', 'typed', 'returned', 'closed')
CASES = ('R1-first-picture', 'R2-tap', 'R3-held-key', 'R4-control-tap', 'R5-keyboard', 'R6-return',
         'R7-way-back', 'R8-terminal-silent', 'R9-pixels')
# The Simulator's screenshot has the display's colour profile, so a colour is a little off.
NEAR = 6
# Points that may be off: under a pointer, a caret or an animation that the recording froze.
MAY_MISS = 0.02
MIN_PROBES = 100
# A press on the picture lands within this many points.
TAP_NEAR = 2.0


def observations(stdout):
    """{step: record} from the test's REMOTE_OBS lines."""
    found = {}
    for line in stdout.splitlines():
        marker = line.find('REMOTE_OBS ')
        if marker < 0:
            continue
        try:
            record = json.loads(line[marker + len('REMOTE_OBS '):])
        except ValueError:
            continue
        if isinstance(record, dict) and isinstance(record.get('step'), str):
            found[record['step']] = record
    return found


def remote(obs, step):
    value = (obs.get(step) or {}).get('remote')
    return value if isinstance(value, dict) else {}


def live(obs, step):
    state = remote(obs, step)
    return state.get('live') is True and state.get('omitted') == 0


def sent(records):
    """What the surface said, in order; a merged wheel or move is one message."""
    return [r['control'] for r in records
            if isinstance(r, dict) and r.get('kind') == 'remote-input' and isinstance(r.get('control'), dict)]


def of(controls, kind, **fields):
    return [c for c in controls if c.get('t') == kind and all(c.get(k) == v for k, v in fields.items())]


def picture_rect(obs, step, truth):
    """The picture in window points: centred in the room it has, never enlarged."""
    room = remote(obs, step).get('picture')
    if not (isinstance(room, list) and len(room) == 4):
        return None
    width, height = truth['width'] / truth['scale'], truth['height'] / truth['scale']
    if width > room[2] + 0.5 or height > room[3] + 0.5:
        return None
    return [room[0] + (room[2] - width) / 2, room[1] + (room[3] - height) / 2, width, height]


def judge_tap(obs, controls, truth):
    before, after = remote(obs, 'first').get('frame'), remote(obs, 'tapped').get('frame')
    if not (live(obs, 'tapped') and isinstance(before, int) and isinstance(after, int) and after > before):
        return False, f'no newer live picture after the tap: {before} -> {after}'
    presses, releases = of(controls, 'press'), of(controls, 'release')
    if not presses or not releases:
        return False, 'no press and release'
    tap = (obs.get('tapped') or {}).get('tap') or [0, 0]
    wanted = [tap[0] * truth['width'] / truth['scale'], tap[1] * truth['height'] / truth['scale']]
    press = presses[0]
    # A tap that hits no control is moved to one near it, by at most half a finger.
    off = max(abs(press.get('x', -1) - wanted[0]), abs(press.get('y', -1) - wanted[1]))
    if off > 22 + TAP_NEAR:
        return False, f"the press at {press.get('x')}, {press.get('y')} is {off:.1f} pt from {wanted}"
    return True, f"press at {press['x']:.1f}, {press['y']:.1f}, {off:.1f} pt from the finger"


def judge_held(controls):
    keys = [c for c in controls if c.get('t') in ('key_down', 'key_up') and c.get('key') == 'right']
    downs = [c for c in keys if c['t'] == 'key_down']
    if not downs or downs[0].get('repeat'):
        return False, 'the key did not go down'
    repeats = sum(1 for c in downs if c.get('repeat'))
    if keys[-1]['t'] != 'key_up' or len(keys) != len(downs) + 1:
        return False, 'the key did not go up once'
    return repeats >= 3, f'{repeats} repeats while it was held for 1.2 s'


def judge_control(controls):
    ctrl = {'ctrl': True}
    pressed = [c for c in of(controls, 'press') if c.get('mods') == ctrl]
    if len(pressed) != 1:
        return False, f'{len(pressed)} presses with Control'
    states = [c.get('mods') for c in of(controls, 'modifiers')]
    return states[:2] == [ctrl, {}], f'announced {states}'


def judge_keyboard(obs, controls):
    if not (obs.get('keyboard') or {}).get('keyboard', 0) > 120:
        return False, 'no software keyboard'
    if (obs.get('typed') or {}).get('keyboard', 999) > 120:
        return False, 'the keyboard did not go away'
    # A window that takes text gets it as text, any other as a key.
    if remote(obs, 'keyboard').get('accepts_text'):
        q, how = of(controls, 'commit', text='q'), 'text'
    else:
        q, how = of(controls, 'key_down', key='q', text='q'), 'a key'
    return len(q) == 1, f'{len(q)} times the letter as {how}'


def judge_return(obs, controls):
    if not live(obs, 'returned'):
        return False, 'no live picture after the return'
    hellos = len(of(controls, 'hello'))
    shown = [c.get('on') for c in of(controls, 'visible')]
    # Within the time iPadOS grants, the link is kept and only told; after it, dialled again.
    return hellos >= 2 or shown == [False, True], f'{hellos} connections, visible {shown}'


def judge_terminal(peer, obs):
    first, last = ((obs.get(step) or {}).get('peer_inputs') for step in ('first', 'returned'))
    heard = [r for r in peer if isinstance(r, dict) and 'ClientShellPaneInput' in r]
    if first is None or first != last:
        return False, f'the terminal behind it got input: {first} -> {last}'
    return not heard, f'{len(heard)} inputs reached the terminal behind the window'


def misses(probes, rect, scale, pixels):
    """(points looked at, points of another colour, the worst of them)."""
    wrong, worst = 0, None
    for x, y, r, g, b in probes:
        # The pixel's middle, in screen pixels.
        at = [int((rect[0] + (x + 0.5) / scale[0]) * scale[1]), int((rect[1] + (y + 0.5) / scale[0]) * scale[1])]
        own = pixels(*at)
        off = max(abs(a - b) for a, b in zip(own, (r, g, b)))
        if off > NEAR:
            wrong += 1
            if worst is None or off > worst[0]:
                worst = (off, [x, y], own, (r, g, b))
    return len(probes), wrong, worst


def judge_pixels(obs, truth, shots):
    """The first two pictures against the colours known from the recording. `shots`:
    {step: (width, pixels)}."""
    reasons = []
    for step, picture in (('first', 0), ('tapped', 1)):
        rect = picture_rect(obs, step, truth)
        window = (obs.get(step) or {}).get('window')
        if rect is None or step not in shots or not window or not window[0]:
            return False, f'{step}: no picture, room or window size'
        width, pixels = shots[step]
        probes = truth['pictures'][picture]['probes']
        seen, wrong, worst = misses(probes, rect, (truth['scale'], width / window[0]), pixels)
        if seen < MIN_PROBES:
            return False, f'{step}: only {seen} known points'
        if wrong > seen * MAY_MISS:
            return False, f'{step}: {wrong} of {seen} points have another colour, the worst {worst}'
        reasons.append(f'{step}: {seen - wrong} of {seen}')
    return True, 'known points as painted by the host: ' + ', '.join(reasons)


def judge(obs, controls, peer, truth, shots):
    first, recorded = remote(obs, 'first'), truth['pictures'][0]['operations']
    return {
        # The wire joins what it can, so fewer arrive than were recorded.
        'R1-first-picture': (live(obs, 'first') and 0 < (first.get('operations') or 0) <= recorded,
                             f"{first.get('operations')} of {recorded} operations, {first.get('omitted')} left out, "
                             f"{first.get('textures')} textures, painted in {first.get('paint_us')} us"),
        'R2-tap': judge_tap(obs, controls, truth),
        'R3-held-key': judge_held(controls),
        'R4-control-tap': judge_control(controls),
        'R5-keyboard': judge_keyboard(obs, controls),
        'R6-return': judge_return(obs, controls),
        'R7-way-back': ('closed' in obs and obs['closed'].get('remote') is None, 'Close shows the terminal'),
        'R8-terminal-silent': judge_terminal(peer, obs),
        'R9-pixels': judge_pixels(obs, truth, shots),
    }


def load_shots(paths):
    spec = importlib.util.spec_from_file_location('screenshot_color', Path(__file__).with_name('screenshot-color.py'))
    color = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(color)
    shots = {}
    for path in paths:
        width, height, channels, rows = color.decode(path.read_bytes())

        def pixels(x, y, rows=rows, channels=channels, width=width, height=height):
            if not (0 <= x < width and 0 <= y < height):
                return (0, 0, 0)
            return tuple(rows[y][x * channels: x * channels + 3])
        shots[path.stem.removeprefix('remote-')] = (width, pixels)
    return shots


def read_lines(path):
    if not path.is_file():
        return []
    found = []
    for line in path.read_text(errors='replace').splitlines():
        try:
            found.append(json.loads(line))
        except ValueError:
            continue
    return found


def run(*command, **kwargs):
    print('REMOTE COMMAND', list(command), flush=True)
    return subprocess.run(command, check=True, text=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', type=Path, default=Path('target/ios-remote-scene'))
    parser.add_argument('--label', default='local')
    parser.add_argument('--app', type=Path, help='an already built .app to install instead of building')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    out = (args.out if args.out.is_absolute() else root / args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    recording, known = out / 'recording.scene', out / 'recording.json'
    run('cargo', 'run', '--locked', '--package', 'yebisu-scene-wire', '--example', 'record-scene', '--',
        str(recording), str(known), cwd=root)
    truth = json.loads(known.read_text())
    if args.app:
        app_path = str(args.app.resolve())
    else:
        app = run('bash', 'scripts/ios/bundle.sh', '--package', 'yebisu', '--bin', 'yebisu', capture_output=True,
                  cwd=root)
        print(app.stderr[-4000:], flush=True)
        app_path = app.stdout.strip().splitlines()[-1]
    resolved = subprocess.check_output(['bash', '-c', 'source scripts/ios/lib.sh; ios_sim_boot "$HERDR_IOS_SIMULATOR"'],
                                       text=True, cwd=root)
    device = resolved.split()[0]
    subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE], text=True, capture_output=True)
    run('xcrun', 'simctl', 'install', device, app_path)
    container = Path(subprocess.check_output(['xcrun', 'simctl', 'get_app_container', device, BUNDLE, 'data'],
                                             text=True).strip())
    documents = container / 'Documents'
    for leftover in ('p4-peer.jsonl', 'p0-smoke.jsonl'):
        (documents / leftover).unlink(missing_ok=True)
    spec = root / 'scripts/ios/smoke-qa'
    run('xcodegen', 'generate', '--spec', str(spec / 'project.yml'), '--project', str(spec))
    result = out / 'result.xcresult'
    if result.exists():
        shutil.rmtree(result)
    environment = {**os.environ, 'TEST_RUNNER_REMOTE_SCENE_FILE': str(recording)}
    test = subprocess.run(['xcodebuild', 'test', '-project', str(spec / 'SmokeOracle.xcodeproj'), '-scheme', 'SmokeOracle',
                           '-destination', 'id=' + device, '-derivedDataPath', str(root / 'target/ios-smoke/build'),
                           '-resultBundlePath', str(result), 'CODE_SIGNING_ALLOWED=NO',
                           '-only-testing:SmokeOracle/SmokeQA/testRemoteScene'],
                          cwd=root, text=True, capture_output=True, env=environment)
    (out / 'xctest.stdout').write_text(test.stdout)
    (out / 'xctest.stderr').write_text(test.stderr)
    subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE], text=True, capture_output=True)
    for name in ('p4-peer.jsonl', 'p0-smoke.jsonl'):
        if (documents / name).is_file():
            shutil.copyfile(documents / name, out / name)
    export = out / 'attachments'
    if export.exists():
        shutil.rmtree(export)
    subprocess.run(['xcrun', 'xcresulttool', 'export', 'attachments', '--path', str(result), '--output-path', str(export)],
                   text=True, capture_output=True)
    shots = []
    manifest = export / 'manifest.json'
    if manifest.is_file():
        for case in json.loads(manifest.read_text()):
            for attachment in case['attachments']:
                name = attachment['suggestedHumanReadableName'].split('_0_')[0]
                if not name.startswith('remote-'):
                    continue  # XCTest's own: a film, its events
                target = out / (name + '.png')
                shutil.copyfile(export / attachment['exportedFileName'], target)
                if name in ('remote-first', 'remote-tapped'):
                    shots.append(target)
    obs = observations(test.stdout)
    verdicts = judge(obs, sent(read_lines(out / 'p0-smoke.jsonl')), read_lines(out / 'p4-peer.jsonl'), truth,
                     load_shots(shots))
    for case in CASES:
        ok, reason = verdicts[case]
        print('REMOTE', case, 'PASS' if ok else 'FAIL', reason, flush=True)
    summary = {'label': args.label, 'xcodebuild_exit': test.returncode, 'observations': obs,
               'cases': {case: {'pass': bool(ok), 'reason': reason} for case, (ok, reason) in verdicts.items()},
               'scope': 'Simulator only; no host, no SSH, no real IME or hardware keyboard, no speed of an iPad'}
    (out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    sys.exit(0 if test.returncode == 0 and all(ok for ok, _ in verdicts.values()) else 1)


if __name__ == '__main__':
    main()
